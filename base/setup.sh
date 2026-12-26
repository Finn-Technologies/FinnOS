#!/bin/bash
# FinnOS base setup — runs INSIDE the machine, with the base image already
# on its disk.
#
#   base/setup.sh                the architecture it is run on
#   base/setup.sh x86_64         the release target
#   base/setup.sh aarch64        the ARM dev machine
#   base/setup.sh apple-silicon  the Apple Silicon bare-metal target
#
# It makes the machine FinnOS's rather than the distribution's it was
# installed from, and it takes everything from this directory: the package
# list, the pacman configuration, the units, the assets and the branding.
# What it does not do is build the shell — that is `make && make install`
# in /opt/finnos, on a machine that has the DRM headers and a display.
#
# The units it installs are the same files the disc carries. The one config
# it does not take from airootfs/ is mkinitcpio.conf: the live medium's copy
# has archiso hooks and would be wrong on a machine that boots from a
# partition, so installed/etc/mkinitcpio.conf is used instead.
set -euo pipefail
set -x

case "${1:-}" in
    x86_64|aarch64) ARCH="$1"; PROFILE="$1" ;;
    apple-silicon) ARCH="aarch64"; PROFILE="apple-silicon" ;;
    "")
        ARCH="$(uname -m)"
        if [ "$ARCH" = "arm64" ]; then ARCH=aarch64; fi
        PROFILE="$ARCH"
        ;;
    *) echo "usage: setup.sh [x86_64|aarch64|apple-silicon]" >&2; exit 2 ;;
esac

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(dirname "$HERE")"
PKGS="$HERE/packages.$PROFILE"
[ -f "$PKGS" ] || { echo "no package list for $PROFILE: $PKGS" >&2; exit 1; }

# The package lists are mkarchiso's format: one name per line, comments
# only at the start of a line. Read them the same way the disc does, so a
# machine and the medium cannot end up with different sets.
list() { sed -e 's/#.*//' -e 's/[[:space:]]//g' "$1" | grep -v '^$'; }

# 1. remove competing desktop stacks if they are already on the machine.
#    FinnOS has its own compositor and hosts Wayland/Qt6 clients; protocol
#    libraries and the optional Xwayland compatibility bridge are allowed.
pacman -Rns --noconfirm xorg-server \
    gtk4 gtkmm3 qt5-base 2>/dev/null || true

# 2. the configuration: the repo list with the desktop ignored by name.
#    Kept once as a backup, because a machine whose pacman.conf is
#    FinnOS's can still be looked at to see what it was.
[ -f /etc/pacman.conf.finn-backup ] || cp /etc/pacman.conf /etc/pacman.conf.finn-backup
PACMAN_CONF_TMP="$(mktemp)"
trap 'rm -f "$PACMAN_CONF_TMP"' EXIT
cat "$HERE/pacman.conf" > "$PACMAN_CONF_TMP"
if [ -n "${FINN_REPO_URL:-}" ]; then
    awk -v url="$FINN_REPO_URL" '
      /^\[finnos\]/ { in_finnos=1 }
      in_finnos && /^\[/ && !/^\[finnos\]/ { in_finnos=0 }
      in_finnos && /^Server[[:space:]]*=/ { print "Server = " url; next }
      { print }
    ' "$PACMAN_CONF_TMP" > "${PACMAN_CONF_TMP}.new" && mv "${PACMAN_CONF_TMP}.new" "$PACMAN_CONF_TMP"
elif [ -f "/var/lib/finn/repo/finnos/os/$ARCH/finnos.db" ]; then
    awk '
      /^\[finnos\]/ { in_finnos=1 }
      in_finnos && /^\[/ && !/^\[finnos\]/ { in_finnos=0 }
      in_finnos && /^Server[[:space:]]*=/ { print "Server = file:///var/lib/finn/repo/$repo/os/$arch"; next }
      { print }
    ' "$PACMAN_CONF_TMP" > "${PACMAN_CONF_TMP}.new" && mv "${PACMAN_CONF_TMP}.new" "$PACMAN_CONF_TMP"
elif [ -f "$ROOT/repo/local/finnos/os/$ARCH/finnos.db" ]; then
    awk -v root="$ROOT" '
      /^\[finnos\]/ { in_finnos=1 }
      in_finnos && /^\[/ && !/^\[finnos\]/ { in_finnos=0 }
      in_finnos && /^Server[[:space:]]*=/ { print "Server = file://" root "/repo/local/$repo/os/$arch"; next }
      { print }
    ' "$PACMAN_CONF_TMP" > "${PACMAN_CONF_TMP}.new" && mv "${PACMAN_CONF_TMP}.new" "$PACMAN_CONF_TMP"
elif ! command -v curl >/dev/null 2>&1 ||
     ! curl -fsI --connect-timeout 2 --max-time 4 "https://repo.finnos.org/finnos/os/$ARCH/finnos.db" >/dev/null 2>&1; then
    echo "WARN: [finnos] repo (repo.finnos.org) is offline/unprovisioned; disabling [finnos] in /etc/pacman.conf so upstream fallback succeeds"
    awk '
      /^\[finnos\]/ { in_finnos=1; print "# [finnos] (offline fallback)"; next }
      in_finnos && /^\[/ { in_finnos=0 }
      in_finnos && /^(SigLevel|Server)/ { print "# " $0; next }
      { print }
    ' "$PACMAN_CONF_TMP" > "${PACMAN_CONF_TMP}.new" && mv "${PACMAN_CONF_TMP}.new" "$PACMAN_CONF_TMP"
fi
if [ "$ARCH" = "x86_64" ]; then
    cat "$HERE/pacman.multilib.conf" >> "$PACMAN_CONF_TMP"
fi
if [ "$PROFILE" = "apple-silicon" ]; then
    install -Dm644 "$HERE/finn-apple-touch-id.service" /etc/systemd/system/finn-apple-touch-id.service
    install -Dm644 "$HERE/apple-silicon/50-finn-touch-id.rules" /etc/polkit-1/rules.d/50-finn-touch-id.rules
    if [ -f "$HERE/apple-silicon/finn-apple-silicon.pacman.conf" ] && [ ! -f /etc/pacman.d/finn-apple-silicon.conf ]; then
        install -Dm644 "$HERE/apple-silicon/finn-apple-silicon.pacman.conf" /etc/pacman.d/finn-apple-silicon.conf
    fi
    if [ -f /etc/pacman.d/finn-apple-silicon.conf ]; then
        if grep -qx '\[asahi-alarm\]' /etc/pacman.d/finn-apple-silicon.conf; then
            apple_repo=asahi
        else
            apple_repo=omarchy
        fi
        "$HERE/apple-silicon/bootstrap-keyring.sh" "$apple_repo" /etc/pacman.d/gnupg
        awk '
          !inserted && /^\[core\]/ {
            print "Include = /etc/pacman.d/finn-apple-silicon.conf"
            print ""
            inserted=1
          }
          { print }
        ' "$PACMAN_CONF_TMP" > "${PACMAN_CONF_TMP}.new" && mv "${PACMAN_CONF_TMP}.new" "$PACMAN_CONF_TMP"
    fi
fi
install -m644 "$PACMAN_CONF_TMP" /etc/pacman.conf
rm -f "$PACMAN_CONF_TMP"
if [ -f "$ROOT/repo/finnos-mirrorlist" ]; then
    install -Dm644 "$ROOT/repo/finnos-mirrorlist" /etc/pacman.d/finnos-mirrorlist
fi

# The x86_64 list names lib32-mesa and wine, which live in [multilib]. A
# missing repository section is not a smaller install: pacman cannot resolve
# the list at all, and the failure arrives halfway through it. It is checked
# here, before the first package is fetched, so the error names the cause.
if [ "$ARCH" = "x86_64" ]; then
    grep -qE '^\[multilib\][[:space:]]*$' /etc/pacman.conf ||
        { echo "error: [multilib] is not enabled in /etc/pacman.conf; the x86_64 package list needs it for Wine" >&2; exit 1; }
fi

# 3. the packages. --needed so a machine that is already FinnOS's is only
#    topped up, and so this can be run again after the list changes.
pacman -Syu --noconfirm
# shellcheck disable=SC2046
pacman -S --needed --noconfirm rust $(list "$PKGS")

# 3b. Linux & Windows compatibility layers: initialize Flathub for Flatpak and
#     install Hangover ARM64 Wine on aarch64 (x86_64 already installs wine from packages.x86_64).
if command -v flatpak >/dev/null 2>&1; then
    flatpak remote-add --if-not-exists --system flathub https://dl.flathub.org/repo/flathub.flatpakrepo 2>/dev/null || true
fi
if [ "$ARCH" = "aarch64" ] && [ ! -x /opt/hangover/usr/bin/wine ] && [ -x "$ROOT/scripts/install-hangover-arm64.sh" ]; then
    "$ROOT/scripts/install-hangover-arm64.sh" || echo "WARN: Hangover ARM64 Wine install skipped (offline or unavailable)"
fi

# 4. the user account: in the groups that own input, video and the seat.
#    By default wheel members authenticate with their password; set
#    FINN_DEV_VM=1 only on a local dev VM where vm/deploy.sh drives sudo
#    non-interactively over SSH.
getent group finn >/dev/null 2>&1 || groupadd finn
SUPP_GROUPS=""
for grp in wheel input video audio seat render; do
    getent group "$grp" >/dev/null 2>&1 || groupadd -f "$grp" 2>/dev/null || true
    if getent group "$grp" >/dev/null 2>&1; then
        SUPP_GROUPS="${SUPP_GROUPS:+$SUPP_GROUPS,}$grp"
    fi
done
if id finn >/dev/null 2>&1; then
    [ -n "$SUPP_GROUPS" ] && usermod -aG "$SUPP_GROUPS" finn
elif [ -n "$SUPP_GROUPS" ]; then
    useradd -m -g finn -G "$SUPP_GROUPS" -s /bin/bash finn
else
    useradd -m -g finn -s /bin/bash finn
fi
install -d -m755 /etc/sudoers.d
rm -f /etc/sudoers.d/wheel /etc/sudoers.d/finn
printf '%%wheel ALL=(ALL:ALL) ALL\n' > /etc/sudoers.d/10-wheel
chmod 0440 /etc/sudoers.d/10-wheel
printf '%%finn ALL=(root) NOPASSWD: /usr/local/bin/finn-display --commit-reported\n' > /etc/sudoers.d/finn-display
chmod 0440 /etc/sudoers.d/finn-display
if [ "${FINN_DEV_VM:-0}" = "1" ]; then
    printf 'finn ALL=(ALL:ALL) NOPASSWD: ALL\n' > /etc/sudoers.d/20-finn-dev
    chmod 0440 /etc/sudoers.d/20-finn-dev
else
    rm -f /etc/sudoers.d/20-finn-dev
fi
if [ ! -f /var/lib/finn/oobe_complete ]; then
    printf 'finn ALL=(root) NOPASSWD: /usr/local/libexec/finn-oobe-apply\n' > /etc/sudoers.d/finn-oobe
    chmod 0440 /etc/sudoers.d/finn-oobe
fi

# 4b. Preinstalled Homebrew at /home/linuxbrew/.linuxbrew owned by finn (handed
#     off to the primary account during OOBE) plus shell profile wiring.
if [ -f "$HERE/airootfs/etc/profile.d/homebrew.sh" ]; then
    install -Dm644 "$HERE/airootfs/etc/profile.d/homebrew.sh" /etc/profile.d/homebrew.sh
fi
if [ "${FINN_SKIP_HOMEBREW:-0}" != "1" ] && [ -x "$ROOT/scripts/install-homebrew.sh" ]; then
    "$ROOT/scripts/install-homebrew.sh" --owner finn:finn --arch "$ARCH" ||
        echo "WARN: Homebrew preinstall skipped (offline or unavailable)"
fi

# 4c. the greeter account. It is not a person: it has no home to keep, no shell
#     to log in with, and one supplementary group (finn) so it can reach the
#     compositor's wayland-0 in /run/finn. finn-login-auth creates it on the
#     live medium through sysusers.d; a machine installed from that medium gets
#     it here, from the same two commands vm/deploy.sh and vm/finn-chroot.sh run.
getent group greeter >/dev/null 2>&1 || groupadd -r greeter
id greeter >/dev/null 2>&1 ||
    useradd -r -g greeter -G finn -d /var/lib/finn-greeter -s /usr/sbin/nologin greeter

# 5. the services the base needs before anything is drawn. sshd is installed
#    (the package list carries it so a machine can be reached without a
#    console) and deliberately not enabled: a network login is a decision
#    someone makes with `systemctl enable --now sshd`, not a default.
#
#    bluetooth.service carries its own ConditionPathIsDirectory on
#    /sys/class/bluetooth, so enabling it on a machine with no radio starts
#    nothing; on a machine with a dongle it is what makes the Bluetooth tile
#    in the Control Center more than an rfkill switch.
systemctl enable seatd
systemctl enable NetworkManager
systemctl enable cups.socket cups.path avahi-daemon.service
systemctl enable bluetooth 2>/dev/null || echo "WARN: bluetooth.service is not on this image"
systemctl enable systemd-timesyncd 2>/dev/null || true
# Guest integration daemons: each unit is gated by systemd
# ConditionVirtualization= (vmware / oracle), so enabling them is a no-op on
# bare metal and automatic when booted inside VMware or VirtualBox.
systemctl enable vmtoolsd.service vmware-vmblock-fuse.service 2>/dev/null || true
systemctl enable vboxservice.service 2>/dev/null || true
if getent group vboxsf >/dev/null 2>&1; then
    usermod -aG vboxsf finn 2>/dev/null || true
fi
mkdir -p /mnt/hgfs

# 6. the system units, straight from this directory. finn-failure.service is
#    pulled in by finn-comp's OnFailure=, so it is installed beside it.
#
#    tty1 belongs to the compositor, not to a login: the old drop-in
#    autologged finn in there, but finn-comp conflicts with getty@tty1 and
#    comes up first, so the getty never ran and the file only ever hid that.
#    It is removed where an older base left one behind.
rm -f /etc/systemd/system/getty@tty1.service.d/autologin.conf
rmdir /etc/systemd/system/getty@tty1.service.d 2>/dev/null || true
install -Dm644 "$HERE/finn-comp.service"    /etc/systemd/system/finn-comp.service
install -Dm644 "$HERE/finn-session.service" /etc/systemd/system/finn-session.service
install -Dm644 "$HERE/finn-user-runtime.service" /etc/systemd/system/finn-user-runtime.service
install -Dm644 "$HERE/finn-shell.service"   /etc/systemd/system/finn-shell.service
install -Dm644 "$HERE/finn-wallpaper.service" /etc/systemd/system/finn-wallpaper.service
install -Dm644 "$HERE/finn-failure.service" /etc/systemd/system/finn-failure.service
install -Dm644 "$HERE/finn-recovery.service" /etc/systemd/system/finn-recovery.service
install -Dm644 "$HERE/finn-update-check.service" /etc/systemd/system/finn-update-check.service
install -Dm644 "$HERE/finn-update-check.timer" /etc/systemd/system/finn-update-check.timer
install -Dm644 "$HERE/finn-boot-health.service" /etc/systemd/system/finn-boot-health.service
install -Dm644 "$HERE/finn-growfs.service" /etc/systemd/system/finn-growfs.service
install -Dm644 "$HERE/finn-macbook-quirks.service" /etc/systemd/system/finn-macbook-quirks.service
install -Dm644 "$HERE/finn-apple-silicon-quirks.service" /etc/systemd/system/finn-apple-silicon-quirks.service
install -Dm644 "$HERE/finn-login-auth.service" /etc/systemd/system/finn-login-auth.service
install -Dm644 "$HERE/finn-greeter.service" /etc/systemd/system/finn-greeter.service
install -Dm644 "$HERE/airootfs/etc/pam.d/finn-login-auth" /etc/pam.d/finn-login-auth
install -Dm644 "$HERE/finn-tmpfiles.conf"   /usr/lib/tmpfiles.d/finn.conf
for rule in systemd/system/seatd.service.d/finn-runtime.conf tmpfiles.d/finn-seatd.conf; do
    install -Dm644 "$HERE/airootfs/usr/lib/$rule" "/usr/lib/$rule"
done
install -Dm644 "$HERE/airootfs/etc/polkit-1/rules.d/50-finn-network.rules" \
    /etc/polkit-1/rules.d/50-finn-network.rules
install -Dm644 "$HERE/airootfs/etc/polkit-1/rules.d/50-finn-media.rules" \
    /etc/polkit-1/rules.d/50-finn-media.rules
if [ -f "$HERE/airootfs/etc/polkit-1/rules.d/50-finn-power.rules" ]; then
    install -Dm644 "$HERE/airootfs/etc/polkit-1/rules.d/50-finn-power.rules" \
        /etc/polkit-1/rules.d/50-finn-power.rules
fi
if [ -x "$ROOT/src/ota/finn-update" ] && [ -d "$ROOT/src/ota/finn_ota" ]; then
    install -Dm755 "$ROOT/src/ota/finn-update" /usr/local/bin/finn-update
    install -d /usr/local/bin/finn_ota
    install -m644 "$ROOT/src/ota/finn_ota/"*.py /usr/local/bin/finn_ota/
fi
if [ -f "$ROOT/ota/grub-ab.cfg" ]; then
    install -Dm644 "$ROOT/ota/grub-ab.cfg" /usr/share/finn/ota/grub-ab.cfg
fi
# The OTA trust anchor: finn-update-check.service refuses to run without it.
if [ -f "$ROOT/ota/finnos-ota-pubkey.pem" ]; then
    install -Dm644 "$ROOT/ota/finnos-ota-pubkey.pem" /etc/finn/ota/pubkey.pem
else
    echo "OTA: no public key in the tree; finn-update-check stays disabled"
fi
systemctl daemon-reload

# tty2 is the rescue console: the compositor owns tty1, so tty1 is not a way
# in, and Ctrl+Alt+F2 reaches a login whether or not the shell is running.
systemctl enable getty@tty2.service 2>/dev/null ||
    echo "WARN: could not enable getty@tty2.service; there is no rescue console"

# 7. the session. Enabling a unit whose binary is not on the machine is a
#    machine that fails at every boot, so the target and the units are only
#    turned on once the session actually exists. Until then the machine
#    boots to a login console and the script says what is missing.
missing=""
[ -x /usr/local/bin/finn-comp ]    || missing="$missing finn-comp"
[ -x /usr/local/bin/finn-session ] || missing="$missing finn-session"
[ -x /usr/local/bin/finn-shell ]   || missing="$missing finn-shell"
# Every session unit's ExecCondition is this binary; without it the units are
# enabled and silently skipped, which is a machine with no session and no
# message. It belongs in the gate for that reason, not because it draws.
[ -x /usr/local/libexec/finn-login-auth ] || missing="$missing finn-login-auth"
if [ -z "$missing" ]; then
    # The session runs as finn and needs /run/user/1000 to exist before the
    # units start; linger is what tells logind to create it without a login.
    loginctl enable-linger finn 2>/dev/null ||
        echo "WARN: could not enable linger for finn; the session needs /run/user/1000"
    # Enable PipeWire & WirePlumber globally for all user sessions so audio
    # works out of the box without manual activation.
    systemctl --global enable pipewire.socket pipewire-pulse.socket wireplumber.service 2>/dev/null || true
    make -C "$ROOT" install-udev-rules
    if udevadm control --reload-rules 2>/dev/null; then
        udevadm trigger --action=add --subsystem-match=backlight
        udevadm trigger --subsystem-match=input
    fi
    systemctl enable finn-comp finn-session finn-shell
    # The login service and the greeter are enabled only once their binaries
    # exist: a unit whose ExecStart is missing fails at every boot. They are
    # outside the missing set, inside the session gate — a machine with the
    # session but no login service keeps the provisioning session, and running
    # setup again before they are built must not turn a working desktop off.
    #
    # finn-login-auth is a socket owner, not a graphical unit, so it has no
    # ordering on the session. The greeter is the display-manager alias, and
    # its own ExecCondition keeps it off while OOBE has not run.
    systemctl enable finn-login-auth ||
        echo "WARN: could not enable finn-login-auth"
    if [ -x /usr/local/bin/finn-greeter ]; then
        systemctl enable finn-greeter ||
            echo "WARN: could not enable finn-greeter"
    else
        echo "WARN: finn-greeter not enabled: /usr/local/bin/finn-greeter is missing"
        echo "      after OOBE there is no login screen, so no session starts without one"
    fi
    if [ -x /usr/local/bin/finn-wallpaper ]; then
        systemctl enable finn-wallpaper
    else
        echo "WARN: finn-wallpaper is missing; the desktop will use the solid theme background"
    fi
    if [ -x /usr/local/bin/finn-update ]; then
        systemctl enable finn-update-check.timer finn-boot-health.service 2>/dev/null || true
    fi
    if [ -x /usr/local/bin/recovery-mode ]; then
        systemctl enable finn-recovery.service 2>/dev/null || true
    fi
    if [ -x /usr/local/libexec/finn-growfs ]; then
        systemctl enable finn-growfs.service 2>/dev/null || true
    fi
    if [ -x /usr/local/bin/finn-macbook-setup ]; then
        systemctl enable finn-macbook-quirks.service 2>/dev/null || true
    fi
    if [ -x /usr/local/bin/finn-apple-silicon-setup ]; then
        systemctl enable finn-apple-silicon-quirks.service 2>/dev/null || true
    fi
    systemctl set-default graphical.target
    echo "session enabled: finn-comp on tty1, finn-session and finn-shell behind it"
else
    echo "not enabled, missing:$missing"
    echo "build it: cd /opt/finnos && make && sudo make install"
    echo "then enable it: sudo systemctl enable --now finn-comp finn-session finn-shell"
    echo "and:            sudo systemctl set-default graphical.target"
fi

# 8. the assets: the fonts, the default wallpaper, every icon, and the app
#    registry the shell draws its tiles from.
mkdir -p /usr/share/fonts/OTF /usr/share/finn/wallpaper /usr/share/finn/icons /usr/share/finn/models /var/lib/finn
cp "$ROOT"/assets/fonts/FixelDisplay/*.otf /usr/share/fonts/OTF/
rm -f /usr/share/finn/wallpaper/setup.webp
install -m644 "$ROOT/assets/wallpaper/default.webp" /usr/share/finn/wallpaper/default.webp
cp "$ROOT"/assets/icons/shell/*.svg "$ROOT"/assets/icons/apps/*.svg /usr/share/finn/icons/
cp "$ROOT"/assets/models/*.glb /usr/share/finn/models/
install -m644 "$ROOT/assets/apps.registry" /usr/share/finn/apps.registry
install -m644 "$ROOT/assets/app-alternatives.tsv" /usr/share/finn/app-alternatives.tsv
printf 'settings\nfiles\nterminal\nnotes\nstore\nviewer\nmonitor\ncalculator\narchive\ncapture\ndeepsystem\nelaris\n' > /var/lib/finn/installed
printf '/usr/local/lib\n' > /etc/ld.so.conf.d/finn.conf
ldconfig 2>/dev/null || true
fc-cache -f >/dev/null
fc-match "Fixel Display" || echo "WARN: Fixel Display not matched, fallback active"
ls /usr/share/finn/icons/ | wc -l

# 8b. the boot splash. The Finn mark lives in the initramfs, so Plymouth is
#     on the framebuffer before the text console can blink a cursor. Install
#     the theme, its config and the machine's initramfs config from base/,
#     then rebuild: a theme on disk that never reached the image is a theme
#     nobody sees. The live medium carries the same four theme files.
mkdir -p /usr/share/plymouth/themes/finnos /etc/plymouth
for f in finnos.plymouth finnos.script mark.png bar-track.png bar-fill.png bar-cap-l.png bar-cap-r.png; do
    install -m644 "$HERE/airootfs/usr/share/plymouth/themes/finnos/$f" \
        "/usr/share/plymouth/themes/finnos/$f"
done
install -m644 "$HERE/airootfs/etc/plymouth/plymouthd.conf" /etc/plymouth/plymouthd.conf
install -m644 "$HERE/installed/etc/mkinitcpio.conf" /etc/mkinitcpio.conf
systemctl enable plymouth-start.service 2>/dev/null ||
    echo "WARN: plymouth-start.service is not available"
if command -v mkinitcpio >/dev/null 2>&1; then
    mkinitcpio -P 2>/dev/null || echo "WARN: initramfs rebuild failed; the boot mark is not in the image yet"
else
    echo "WARN: mkinitcpio is missing; the installed kernel keeps its old initramfs"
fi

# 9. the branding. os-release is what tools read to know what this machine
#    is; issue and motd are what a person reads at the console. The issue
#    and motd under airootfs are the install medium's, and say so; a machine
#    installed from that medium gets the installed pair instead.
[ -f /etc/os-release.finn-backup ] || cp /etc/os-release /etc/os-release.finn-backup 2>/dev/null || true
install -m644 "$HERE/airootfs/etc/os-release" /etc/os-release
install -m644 "$HERE/installed/etc/issue" /etc/issue
install -m644 "$HERE/installed/etc/motd" /etc/motd

# The hostname is the machine's, not the image's: a fleet of machines all
# called finnos is a fleet nobody can tell apart. It is set only when it
# still has the name the installer gave it, and FINN_KEEP_HOSTNAME=1 says
# to leave even that alone.
if [ "${FINN_KEEP_HOSTNAME:-0}" = "1" ]; then
    echo "keeping the hostname: $(cat /etc/hostname 2>/dev/null || hostname)"
elif [ "$(cat /etc/hostname 2>/dev/null || echo finnos)" = "finnos" ]; then
    hostnamectl set-hostname finnos 2>/dev/null || echo finnos > /etc/hostname
    echo "hostname set to finnos"
else
    echo "hostname left as $(hostname): it is not the default one"
fi

# 10. the sources, so the machine can build the compositor and the control
#     plane. This is the machine with the DRM headers.
mkdir -p /opt/finnos
tar -C "$ROOT" --exclude=target -cf - apps rust | tar -C /opt/finnos -xf -
for d in src assets ui sdk docs base vm tools repo ota scripts; do
    cp -r "$ROOT/$d" /opt/finnos/ 2>/dev/null || true
done
for f in Makefile CMakeLists.txt VERSION README.md NAMING.md; do
    cp "$ROOT/$f" /opt/finnos/ 2>/dev/null || true
done
chown -R finn:finn /opt/finnos

echo
echo "FinnOS base ready on $ARCH."
echo "  session    /usr/local/bin/finn-comp on tty1"
echo "  broker     finn-session as finn, Wayland at /run/finn/wayland-0"
echo "  shell      finn-shell as a layer-shell client"
echo "  rescue     Ctrl+Alt+F2, a getty on tty2"
echo "  sshd       installed, not enabled"
if [ "${FINN_DEV_VM:-0}" = "1" ]; then
    echo "  accounts   finn (wheel, dev-VM NOPASSWD sudo), root"
else
    echo "  accounts   finn (wheel, password sudo via /etc/sudoers.d/10-wheel), root"
fi
if [ -n "$missing" ]; then
    echo
    echo "The session is not enabled yet; the machine boots to a login console."
fi
