#!/bin/bash
# Deploy the FinnOS sources to the dev VM, build them there, and restart the
# session.
#
#   vm/deploy.sh              build and install everything
#   vm/deploy.sh --no-restart build and install, leave the session alone
#
# The VM is the build machine: it has the DRM headers, the GPU stack, the
# fonts and a wayland-scanner. The host is only an editor.
set -euo pipefail

HOST="${FINN_HOST:-finn@10.211.55.6}"

# FINN_SSH_OPTS is extra options for ssh and scp, for a VM that is reached
# through a config file rather than an address: vm/lima-setup.sh sets it to
# "-F <the instance's ssh.config>". It is split on spaces, so a path in it
# cannot contain one.
# shellcheck disable=SC2086
rsh() { ssh ${FINN_SSH_OPTS:-} "$@"; }
REMOTE="${FINN_REMOTE:-~/finnos}"
RESTART=1
if [ "$#" -eq 1 ] && [ "$1" = "--no-restart" ]; then
    RESTART=0
elif [ "$#" -ne 0 ]; then
    echo "usage: vm/deploy.sh [--no-restart]" >&2
    exit 2
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

if rsh "$HOST" 'test "$(id -u)" -eq 0' 2>/dev/null; then
    SUDO=""
elif rsh "$HOST" 'sudo -n true' 2>/dev/null; then
    SUDO="sudo -n"
else
    echo "error: $HOST is not reachable, is not root, or has no passwordless sudo" >&2
    exit 1
fi

if ! rsh "$HOST" 'test ! -e /var/lib/pacman/db.lck'; then
    echo "error: cannot confirm /var/lib/pacman/db.lck is free on $HOST, check the package manager before retrying" >&2
    exit 1
fi

echo "==> syncing $ROOT -> $HOST:$REMOTE"
# Expand a leading ~/ on the guest. The rest is one literal shell argument
# wherever the source directory appears in the remote commands.
# shellcheck disable=SC2088
case "$REMOTE" in
    '~/'*) printf -v REMOTE '~/%q' "${REMOTE#\~/}" ;;
    *) printf -v REMOTE '%q' "$REMOTE" ;;
esac

# Include new sources while honoring local Git excludes for bulky captures
# and build products. A tracked file might already be deleted on disk.
source_paths() {
    if [ -e .git ]; then
        git ls-files --cached --others --exclude-standard -z \
            --exclude='/*.md' --exclude='.env*' --exclude='.captures/' \
            --exclude='*.qcow2' --exclude='*.dSYM/' --exclude='*.iso' \
            --exclude='*.obj' --exclude='*.efi' --exclude='rust/target/' |
            while IFS= read -r -d '' path; do
                if [ -f "$path" ] || [ -L "$path" ]; then
                    printf '%s\0' "$path"
                fi
            done
        return
    fi

    find . \( -name .git -o -name .commandcode -o -name .DS_Store \
        -o -name .captures -o -name .ruff_cache -o -name '.env*' \
        -o -name 'firmware*.tar*' -o -name 'apple-firmware-*.pkg.tar.*' \
        -o -name build -o -name dist -o -name __pycache__ -o -name .venv \
        -o -name '*.dSYM' -o -name '*.iso' -o -name '*.qcow2' \
        -o -name '*.o' -o -name '*.a' -o -name '*.so' -o -name '*.moc' \
        -o -path './src/boot/*.obj' -o -path './src/boot/*.efi' \
        -o -path './rust/target' -o -path './rust/*/target' \
        -o -path './src/comp/finn-comp' -o -path './src/session/finn-session' \
        -o -path './src/darwin/finn-darwin' -o -path './src/ohos/finn-ohos' \
        -o -path './src/shell/finn-shell' -o -path './apps/recovery-mode/recovery-mode' \
        -o \( -path './apps/*/finn-*' ! -name '*.*' \) \
        -o \( -path './tests/unit/test_*' ! -name '*.*' \) \
    \) -prune -o \( -type f -o -type l \) -print0
}

(
    cd "$ROOT"
    source_paths | COPYFILE_DISABLE=1 tar -cf - --no-recursion --null -T -
) | rsh "$HOST" "mkdir -p -- $REMOTE && tar -C $REMOTE -xf -"

echo "==> preparing the build environment"
rsh "$HOST" "
    set -e
    if [ -z \"\$($SUDO pacman-key --list-keys 2>/dev/null)\" ]; then
        $SUDO pacman-key --init
        $SUDO pacman-key --populate
    fi
    $SUDO pacman -S --needed --noconfirm --ignore=systemd --ignore=systemd-libs \
        base-devel cmake ninja pkgconf wayland wayland-protocols \
        libxkbcommon freetype2 fontconfig libwebp libdrm libinput mesa seatd \
        grim qt6-base qt6-wayland qt6-svg qt6-imageformats qt6-tools qt6-declarative qt6-webengine \
        ca-certificates vulkan-icd-loader vulkan-virtio vulkan-swrast libx11 libxcursor libxi libxrandr libxkbcommon-x11 qt6-shadertools layer-shell-qt xorg-xwayland ttf-dejavu \
        libcups cups cups-filters ghostscript avahi ipp-usb qpdf \
        pipewire pipewire-pulse wireplumber \
        xdg-desktop-portal xdg-desktop-portal-gtk xdg-user-dirs xdg-utils \
        desktop-file-utils shared-mime-info \
        flatpak fuse3 aria2 curl git procps-ng file
    $SUDO pacman -S --needed --noconfirm pipewire-alsa brightnessctl 2>/dev/null || true
    if [ \"\$(uname -m)\" = \"x86_64\" ]; then
        $SUDO pacman -S --needed --noconfirm wine winetricks wine-mono wine-gecko 2>/dev/null || true
    elif [ \"\$(uname -m)\" = \"aarch64\" ] && [ ! -x /opt/hangover/usr/bin/wine ]; then
        $SUDO bash $REMOTE/scripts/install-hangover-arm64.sh 2>/dev/null || true
    fi
    $SUDO flatpak remote-add --if-not-exists --system flathub https://dl.flathub.org/repo/flathub.flatpakrepo 2>/dev/null || true
"

echo "==> preparing the dev user"
rsh "$HOST" "
    set -e
    if ! id -u finn >/dev/null 2>&1; then
        $SUDO useradd -m -G wheel,input,video,render -s /bin/bash finn
        if getent group seat >/dev/null; then
            $SUDO usermod -aG seat finn
        fi
        $SUDO passwd -d finn
        $SUDO install -d -m755 /etc/sudoers.d
        $SUDO rm -f /etc/sudoers.d/wheel /etc/sudoers.d/finn
        printf '%%wheel ALL=(ALL:ALL) ALL\n' | $SUDO tee /etc/sudoers.d/10-wheel >/dev/null
        $SUDO chmod 0440 /etc/sudoers.d/10-wheel
        echo 'finn ALL=(ALL:ALL) NOPASSWD: ALL' | $SUDO tee /etc/sudoers.d/20-finn-dev >/dev/null
        $SUDO chmod 0440 /etc/sudoers.d/20-finn-dev
    fi
    if [ ! -f /var/lib/finn/oobe_complete ]; then
        printf 'finn ALL=(root) NOPASSWD: /usr/local/libexec/finn-oobe-apply\n' | $SUDO tee /etc/sudoers.d/finn-oobe >/dev/null
        $SUDO chmod 0440 /etc/sudoers.d/finn-oobe
    fi
    $SUDO usermod -aG audio finn 2>/dev/null || true
    $SUDO loginctl enable-linger finn 2>/dev/null || true
    $SUDO systemctl --global enable pipewire.socket pipewire-pulse.socket wireplumber.service 2>/dev/null || true
    $SUDO runuser -u finn -- flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo 2>/dev/null || true
    BREW_USER=\$(cat /var/lib/finn/primary_user 2>/dev/null | tr -d '[:space:]')
    [ -n \"\$BREW_USER\" ] && id -u \"\$BREW_USER\" >/dev/null 2>&1 || BREW_USER=finn
    if getent group audio >/dev/null; then
        $SUDO usermod -aG audio \"\$BREW_USER\"
    fi
    BREW_GRP=\$(id -gn \"\$BREW_USER\" 2>/dev/null || printf '%s' \"\$BREW_USER\")
    $SUDO install -Dm644 $REMOTE/base/airootfs/etc/profile.d/homebrew.sh /etc/profile.d/homebrew.sh
    if [ \"\${FINN_SKIP_HOMEBREW:-0}\" != \"1\" ] && [ -f $REMOTE/scripts/install-homebrew.sh ]; then
        # The Homebrew owner may be unable to read the SSH user's directory.
        (
            BREW_INSTALLER=\$(cd $REMOTE && pwd)/scripts/install-homebrew.sh &&
                cd / &&
                $SUDO bash \"\$BREW_INSTALLER\" --owner \"\${BREW_USER}:\${BREW_GRP}\"
        ) || true
    fi
"

echo "==> building"
rsh "$HOST" 'bash -e -o pipefail -s' <<EOF
cd $REMOTE
if [ "${FINN_CLEAN:-0}" = "1" ]; then
    make clean >/dev/null
fi
make -j"\$(nproc)" 2>&1 | tail -40
EOF

echo "==> installing"
rsh "$HOST" "cd $REMOTE && $SUDO make install && \
             if [ -f src/compat/wl_clamp.c ]; then \
                 $SUDO gcc -shared -fPIC -O2 -o /usr/local/lib/libfinn_wl_clamp.so src/compat/wl_clamp.c -ldl -lwayland-client; \
             fi && \
             $SUDO QT_QPA_PLATFORM=offscreen /usr/local/bin/finn-cursors /usr/share/finn/pointers /usr/share/icons && \
             $SUDO install -d /var/lib/finn && \
             printf 'settings\\nfiles\\nterminal\\nnotes\\nstore\\nviewer\\nmonitor\\ncalculator\\narchive\\ncapture\\ndeepsystem\\nelaris\\n' | $SUDO tee /var/lib/finn/installed >/dev/null && \
             printf '/usr/local/lib\\n' | $SUDO tee /etc/ld.so.conf.d/finn.conf >/dev/null && \
             $SUDO ldconfig && \
             $SUDO chgrp -R finn /usr/share/finn /var/lib/finn"

echo "==> installing the session units & FinnOS identity"
rsh "$HOST" "cd $REMOTE && \
             $SUDO install -Dm644 base/airootfs/etc/os-release /etc/os-release && \
             $SUDO install -Dm644 base/airootfs/etc/os-release /usr/lib/os-release && \
             $SUDO install -Dm644 base/installed/etc/issue /etc/issue && \
             $SUDO install -Dm644 base/installed/etc/motd /etc/motd && \
             $SUDO hostnamectl set-hostname finnos 2>/dev/null || printf 'finnos\n' | $SUDO tee /etc/hostname >/dev/null && \
             $SUDO install -Dm644 base/finn-comp.service /etc/systemd/system/finn-comp.service && \
             $SUDO install -Dm644 base/finn-session.service /etc/systemd/system/finn-session.service && \
             $SUDO install -Dm644 base/finn-user-runtime.service /etc/systemd/system/finn-user-runtime.service && \
             $SUDO install -Dm644 base/finn-shell.service /etc/systemd/system/finn-shell.service && \
             $SUDO install -Dm644 base/finn-wallpaper.service /etc/systemd/system/finn-wallpaper.service && \
             $SUDO install -Dm644 base/finn-failure.service /etc/systemd/system/finn-failure.service && \
             $SUDO install -Dm644 base/finn-growfs.service /etc/systemd/system/finn-growfs.service && \
             $SUDO install -Dm644 base/finn-login-auth.service /etc/systemd/system/finn-login-auth.service && \
             $SUDO install -Dm644 base/finn-greeter.service /etc/systemd/system/finn-greeter.service && \
             $SUDO install -Dm644 base/airootfs/etc/pam.d/finn-login-auth /etc/pam.d/finn-login-auth && \
             $SUDO install -Dm644 base/finn-tmpfiles.conf /usr/lib/tmpfiles.d/finn.conf && \
             $SUDO install -Dm644 base/airootfs/usr/lib/systemd/system/seatd.service.d/finn-runtime.conf /usr/lib/systemd/system/seatd.service.d/finn-runtime.conf && \
             $SUDO install -Dm644 base/airootfs/usr/lib/tmpfiles.d/finn-seatd.conf /usr/lib/tmpfiles.d/finn-seatd.conf && \
             $SUDO install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-network.rules /etc/polkit-1/rules.d/50-finn-network.rules && \
             $SUDO install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-power.rules /etc/polkit-1/rules.d/50-finn-power.rules && \
             $SUDO udevadm control --reload-rules && \
             $SUDO udevadm trigger --action=add --subsystem-match=backlight && \
             $SUDO udevadm trigger --subsystem-match=input && \
             if [ -e /dev/fb0 ] && $SUDO grep -q 'virgl.*: no' /sys/kernel/debug/dri/0/virtio-gpu-features 2>/dev/null; then \
                 $SUDO install -d -m755 /etc/finn /etc/systemd/system/finn-comp.service.d && \
                 $SUDO rm -f /etc/systemd/system/finn-comp.service.d/10-qemu-fb.conf && \
                 if [ ! -f /etc/finn/kms.json ]; then \
                      printf '{\n  \"device\": \"/dev/dri/card0\",\n  \"outputs\": [\n    { \"name\": \"Virtual1\", \"mode\": \"1440x900\" }\n  ]\n}\n' | $SUDO tee /etc/finn/kms.json >/dev/null; \
                 fi && \
                 printf '[Service]\nEnvironment=QT_QPA_PLATFORM=linuxfb\nEnvironment=QT_QPA_FB_DRM=1\nEnvironment=QT_QPA_FB_HIDECURSOR=1\nEnvironment=QT_QPA_KMS_CONFIG=/etc/finn/kms.json\nEnvironment=QT_QPA_EGLFS_KMS_CONFIG=/etc/finn/kms.json\nEnvironment=QT_QUICK_BACKEND=software\n' | $SUDO tee /etc/systemd/system/finn-comp.service.d/renderer.conf >/dev/null; \
             else \
                 $SUDO rm -f /etc/systemd/system/finn-comp.service.d/renderer.conf; \
             fi && \
             $SUDO systemd-tmpfiles --create /usr/lib/tmpfiles.d/finn.conf /usr/lib/tmpfiles.d/finn-seatd.conf && \
             ( $SUDO getent group greeter >/dev/null 2>&1 || $SUDO groupadd -r greeter ) && \
             ( $SUDO id greeter >/dev/null 2>&1 || $SUDO useradd -r -g greeter -G finn -d /var/lib/finn-greeter -s /usr/sbin/nologin greeter ) && \
             $SUDO systemctl daemon-reload && \
             $SUDO systemctl enable --now cups.socket cups.path avahi-daemon.service && \
             $SUDO systemctl enable seatd finn-comp finn-session finn-shell finn-wallpaper getty@tty2.service && \
             if [ -x /usr/local/libexec/finn-login-auth ]; then \
                 $SUDO systemctl enable finn-login-auth || echo 'WARN: could not enable finn-login-auth'; \
             else \
                 echo 'WARN: finn-login-auth not enabled: /usr/local/libexec/finn-login-auth is missing'; \
             fi && \
             if [ -x /usr/local/bin/finn-greeter ]; then \
                 $SUDO systemctl enable finn-greeter || echo 'WARN: could not enable finn-greeter'; \
             else \
                 echo 'WARN: finn-greeter not enabled: /usr/local/bin/finn-greeter is missing'; \
             fi && \
             $SUDO systemctl set-default graphical.target"

if [ "$RESTART" = "1" ]; then
    echo "==> restarting the session"
    rsh "$HOST" "$SUDO bash -se -o pipefail" <<'RESTART'
trap 'journalctl -u finn-comp -n 8 --no-pager -o cat || true' EXIT

# The signed-in account can differ from the first account created by OOBE.
if [ -e /run/finn/login-user ]; then
    if ! { IFS= read -r account && IFS= read -r marker_uid &&
           ! IFS= read -r extra && [ -z "$extra" ]; } < /run/finn/login-user ||
       [ -z "$account" ] || ! uid=$(id -u -- "$account") ||
       [ "$uid" = 0 ] || [ "$uid" != "$marker_uid" ]; then
        echo "error: cannot resolve the active FinnOS login" >&2
        exit 1
    fi
    state=logged_in
else
    account=$(cat /var/lib/finn/primary_user 2>/dev/null || true)
    if [ -z "$account" ] || ! uid=$(id -u -- "$account") || [ "$uid" = 0 ]; then
        account=finn
        uid=$(id -u finn)
    fi
    state=provisioning
    if [ -f /var/lib/finn/oobe_complete ]; then state=greeter; fi
fi

# Recreate a running user manager only if it predates audio group membership.
if audio_gid=$(getent group audio | cut -d: -f3) && [ -n "$audio_gid" ]; then
    usermod -aG audio -- "$account" 2>/dev/null || true
    manager=$(systemctl show -p MainPID --value "user@$uid.service")
    if [ "${manager:-0}" -gt 0 ] && [ -r "/proc/$manager/status" ] &&
       ! grep -Eq "^Groups:.*[[:space:]]${audio_gid}([[:space:]]|$)" "/proc/$manager/status"; then
        systemctl restart "user@$uid.service"
    fi
fi
systemctl start seatd "user@$uid.service"
runuser -u "$account" -- env XDG_RUNTIME_DIR="/run/user/$uid" \
    DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" \
    systemctl --user restart pipewire.socket pipewire-pulse.socket \
        pipewire.service pipewire-pulse.service wireplumber.service ||
    echo "warning: could not restart audio for $account" >&2
systemctl stop getty@tty1.service finn-failure.service 2>/dev/null || true

units=(seatd finn-comp finn-login-auth)
if [ "$state" = greeter ]; then
    units+=(finn-greeter)
else
    units+=(finn-session finn-shell finn-wallpaper)
fi
systemctl reset-failed "${units[@]}" 2>/dev/null || true
if [ "$state" = logged_in ]; then
    # Starting login-auth with the broker down would clear the login marker.
    systemctl restart finn-session finn-shell finn-wallpaper
    systemctl restart finn-login-auth
else
    if [ -e /run/finn/login-user ]; then
        echo "error: a login started during deployment, retry the restart" >&2
        exit 1
    fi
    # Setup may have finished since the previous start. Stop clients of
    # the old display before replacing it in either signed-out state.
    systemctl stop finn-greeter finn-shell finn-wallpaper finn-session
    systemctl restart finn-login-auth
    systemctl restart finn-comp
    sleep 2
    if [ "$state" = greeter ]; then
        systemctl restart finn-greeter
    else
        systemctl restart finn-session finn-shell finn-wallpaper
    fi
fi

# is-active with several names succeeds when any one unit is active.
sleep 1
for unit in "${units[@]}"; do
    if ! systemctl is-active --quiet "$unit"; then
        echo "error: $unit is inactive after deployment" >&2
        exit 1
    fi
done
RESTART
fi

echo "==> done"
