#!/bin/bash
# FinnOS chroot config — runs inside /mnt via arch-chroot.
#
# Configures the installed system cleanly offline:
#   - Preserves user accounts, passwords, hostname, timezone, and OOBE completion
#     when FINN_REINSTALL=1.
#   - Skips rebuilding FinnOS from source when pre-built binaries already exist
#     in the offline OS image (rebuilds offline from /opt/finnos otherwise).
#   - Installs UEFI (finn-boot/systemd-boot when ESP is mounted at /boot on GPT,
#     or GRUB UEFI when ESP is mounted at /boot/efi for 100 MiB Windows ESPs /
#     MBR UEFI) and/or Legacy BIOS GRUB (i386-pc on MBR or GPT+BIOS-Boot).
#   - Enables os-prober AND writes deterministic /etc/grub.d/40_custom dual-boot
#     entries for detected Windows, macOS, and Linux installations so dual-boot
#     with ANY OS works reliably out of the box.
set -euo pipefail
HOST="${FINN_HOST_URL:-}"
SRC=/root/finnos-src
[ -d "$SRC" ] || SRC=/opt/finnos
OFFLINE="${FINN_OFFLINE:-0}"
REINSTALL="${FINN_REINSTALL:-0}"
REPAIR_ONLY="${FINN_REPAIR_ONLY:-0}"

post() {
    [ "$OFFLINE" = 0 ] && [ -n "$HOST" ] || return 0
    curl -s -X POST --data-binary @/tmp/finn-chroot.log "$HOST/log" -o /dev/null 2>/dev/null || true
}

STEP="start"
PW=""
CREDS_SHOWN=0

credentials() {
    [ -n "$PW" ] || return 0
    [ "$CREDS_SHOWN" = 0 ] || return 0
    CREDS_SHOWN=1
    if [ -n "${FINN_PASSWORD:-}" ]; then
        echo "  operator-supplied credentials are omitted from this log."
        return 0
    fi
    cat <<EOF

  Credentials, shown once:
    user  finn   password  $PW
    root  locked (use sudo as finn)
  Change finn's password with: passwd
  sshd is installed and not enabled.
EOF
}

failed() {
    local rc=$?
    [ "$rc" -eq 0 ] && return 0
    echo "FINN_CHROOT_FAILED: \"$STEP\" exited $rc" >&2
    credentials >&2
}
trap failed EXIT

step() {
    STEP="$1"
    printf '\n=== %s ===\n' "$1"
    post
}

# get <destination> <path-in-the-tree>
get() {
    if [ -f "$SRC/$2" ]; then
        install -D -m 644 "$SRC/$2" "$1"
    elif [ -f "/opt/finnos/$2" ]; then
        install -D -m 644 "/opt/finnos/$2" "$1"
    elif [ "$OFFLINE" = 0 ] && [ -n "$HOST" ]; then
        curl -fsSLo "$1" "$HOST/$2"
    else
        echo "error: missing local payload file $2 (offline mode)" >&2
        exit 1
    fi
}

install_update_client() (
    local source=$1 bin=$2
    # A prebuilt desktop can come from an older image than the installer's
    # boot menu. Keep the updater and its Python modules on the same revision.
    if [ -d "$source" ]; then
        [ ! -L "$bin/finn_ota" ] && [ ! -L "$bin/finn-update" ] ||
            { echo "error: unexpected update client link" >&2; exit 1; }
        mkdir -p "$bin"
        # Older Bash releases drop function locals before an EXIT trap on failure.
        stage="$(mktemp -d "$bin/.finn-update.XXXXXXXX")"
        trap 'rm -rf -- "$stage"' EXIT
        mkdir "$stage/finn_ota"
        install -m755 "$source/finn-update" "$stage/"
        install -m644 "$source"/finn_ota/*.py "$stage/finn_ota/"
        python3 -I -B "$stage/finn-update" --help >/dev/null
        install -d -m755 "$bin/finn_ota"
        install -m644 "$stage"/finn_ota/*.py "$bin/finn_ota/"
        install -m755 "$stage/finn-update" "$bin/"
    fi
    if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        [ -x "$bin/finn-update" ] ||
            { echo "error: A/B installation requires finn-update" >&2; exit 1; }
        python3 -I -B "$bin/finn-update" --help >/dev/null
    fi
)

initialize_package_keys() (
    ring=$1
    if [ -L "$ring" ]; then
        echo "error: refusing a symlink for the package keyring" >&2
        exit 1
    fi
    [ ! -s "$ring/pubring.gpg" ] || exit 0

    # The live keyring is on tmpfs. Each installed PC needs its own
    # local signing key and the public keys shipped with the image.
    # Give pacman-key the directory explicitly so it can bootstrap
    # before pacman-conf tries to resolve a missing GPGDir.
    trap 'gpgconf --homedir "$ring" --kill all || true' EXIT
    pacman-key --gpgdir "$ring" --init
    pacman-key --gpgdir "$ring" --populate
    test -s "$ring/pubring.gpg"
    test -s "$ring/trustdb.gpg"
)

enable_base_mirrors() (
    list=$1
    [ "$OFFLINE" = 1 ] && [ "$REINSTALL" = 0 ] && [ "$CHROOT_ARCH" = x86_64 ] || exit 0
    [ -f "$list" ] && [ ! -L "$list" ] || exit 0
    if grep -qE '^[[:space:]]*Server[[:space:]]*=' "$list"; then exit 0; fi

    # The stock list can ship entirely commented out. A local administrator
    # may also have disabled every server deliberately.
    if ! LC_ALL=C pacman --color never -Qii pacman-mirrorlist |
            grep -F -- "$list [unmodified]" >/dev/null; then
        echo "note: check base package mirrors in $list"
        exit 0
    fi
    tmp=$(mktemp "$list.XXXXXX")
    trap 'rm -f -- "$tmp"' EXIT
    awk '
        /^## / { worldwide = ($0 == "## Worldwide") }
        worldwide && enabled < 2 && /^#Server = https:\/\/[A-Za-z0-9.-]+(\/[A-Za-z0-9_.~-]+)*\/\$repo\/os\/\$arch$/ {
            sub(/^#/, "")
            ++enabled
        }
        { print }
    ' "$list" >"$tmp"
    if ! grep -q '^Server = https://' "$tmp"; then
        echo "note: check base package mirrors in $list"
        exit 0
    fi
    chmod 0644 "$tmp"
    mv -f -- "$tmp" "$list"
)

: "${ROOTUUID:?the installer must pass ROOTUUID}"
: "${FINN_DISK:?the installer must pass FINN_DISK}"
echo "ROOTUUID=$ROOTUUID"
echo "FINN_DISK=$FINN_DISK"

if [ "$REPAIR_ONLY" != 1 ]; then
    step "base config"
    if [ "$REINSTALL" != 1 ] || [ ! -e /etc/localtime ]; then
        TZ_NAME="${FINN_TIMEZONE:-UTC}"
        if [ ! -f "/usr/share/zoneinfo/$TZ_NAME" ]; then
            echo "WARN: timezone '$TZ_NAME' not found under /usr/share/zoneinfo; falling back to UTC"
            TZ_NAME="UTC"
        fi
        ln -sf "/usr/share/zoneinfo/$TZ_NAME" /etc/localtime
        hwclock --systohc 2>/dev/null || true
    fi
    if [ "$REINSTALL" != 1 ] || [ ! -s /etc/locale.conf ]; then
        echo "en_US.UTF-8 UTF-8" > /etc/locale.gen
        locale-gen 2>/dev/null || true
        echo "LANG=en_US.UTF-8" > /etc/locale.conf
    fi
    if [ "$REINSTALL" != 1 ] || [ ! -s /etc/hostname ]; then
        get /etc/hostname base/airootfs/etc/hostname
        HOST_NAME="${FINN_HOSTNAME:-$(cat /etc/hostname 2>/dev/null || echo finnos)}"
        printf '%s\n' "$HOST_NAME" > /etc/hostname
    else
        HOST_NAME="$(cat /etc/hostname 2>/dev/null || echo finnos)"
    fi
    get /etc/os-release base/airootfs/etc/os-release
    get /etc/issue base/installed/etc/issue
    get /etc/motd base/installed/etc/motd
    get /etc/pacman.conf base/pacman.conf
    get /etc/pacman.d/finnos-mirrorlist repo/finnos-mirrorlist
    CHROOT_ARCH="$(uname -m)"
    if [ -n "${FINN_REPO_URL:-}" ]; then
        awk -v url="$FINN_REPO_URL" '
          /^\[finnos\]/ { in_finnos=1 }
          in_finnos && /^\[/ && !/^\[finnos\]/ { in_finnos=0 }
          in_finnos && /^Server[[:space:]]*=/ { print "Server = " url; next }
          { print }
        ' /etc/pacman.conf > /etc/pacman.conf.new && mv /etc/pacman.conf.new /etc/pacman.conf
    elif [ -f "/var/lib/finn/repo/finnos/os/$CHROOT_ARCH/finnos.db" ]; then
        awk '
          /^\[finnos\]/ { in_finnos=1 }
          in_finnos && /^\[/ && !/^\[finnos\]/ { in_finnos=0 }
          in_finnos && /^Server[[:space:]]*=/ { print "Server = file:///var/lib/finn/repo/$repo/os/$arch"; next }
          { print }
        ' /etc/pacman.conf > /etc/pacman.conf.new && mv /etc/pacman.conf.new /etc/pacman.conf
    elif [ "$OFFLINE" = 1 ] || ! command -v curl >/dev/null 2>&1 ||
         ! curl -fsI --connect-timeout 2 --max-time 4 "https://repo.finnos.org/finnos/os/$CHROOT_ARCH/finnos.db" >/dev/null 2>&1; then
        echo "note: disabling [finnos] placeholder in /etc/pacman.conf (offline install)"
        awk '
          /^\[finnos\]/ { in_finnos=1; print "# [finnos] (offline fallback)"; next }
          in_finnos && /^\[/ { in_finnos=0 }
          in_finnos && /^(SigLevel|Server)/ { print "# " $0; next }
          { print }
        ' /etc/pacman.conf > /etc/pacman.conf.new && mv /etc/pacman.conf.new /etc/pacman.conf
    fi
    if [ "$(uname -m)" = 'x86_64' ]; then
        MULTILIB_CONF="$(mktemp)"
        get "$MULTILIB_CONF" base/pacman.multilib.conf
        cat "$MULTILIB_CONF" >> /etc/pacman.conf
        rm -f "$MULTILIB_CONF"
        grep -Fqx '[multilib]' /etc/pacman.conf ||
            { echo "error: [multilib] was not applied to /etc/pacman.conf" >&2; exit 1; }
    fi
    printf '127.0.0.1 localhost\n::1 localhost\n127.0.1.1 %s.localdomain %s\n' "$HOST_NAME" "$HOST_NAME" > /etc/hosts

    if [ "$OFFLINE" = 1 ]; then
        step "package keyring"
        initialize_package_keys /etc/pacman.d/gnupg
        enable_base_mirrors /etc/pacman.d/mirrorlist
    fi

    step "accounts"
    mkdir -p /etc/sudoers.d
    getent group finn >/dev/null 2>&1 || groupadd finn
    SUPP_GROUPS=""
    for grp in wheel input video render seat; do
        getent group "$grp" >/dev/null 2>&1 || groupadd -f "$grp" 2>/dev/null || true
        if getent group "$grp" >/dev/null 2>&1; then
            SUPP_GROUPS="${SUPP_GROUPS:+$SUPP_GROUPS,}$grp"
        fi
    done
    if [ "$REINSTALL" = 1 ] && id finn >/dev/null 2>&1; then
        echo "reinstall: preserving existing user accounts and passwords"
        [ -n "$SUPP_GROUPS" ] && usermod -aG "$SUPP_GROUPS" finn
    else
        if id finn >/dev/null 2>&1; then
            [ -n "$SUPP_GROUPS" ] && usermod -aG "$SUPP_GROUPS" finn
            mkdir -p /home/finn
            chown finn:finn /home/finn
        elif [ -n "$SUPP_GROUPS" ]; then
            useradd -m -g finn -G "$SUPP_GROUPS" -s /bin/bash finn
        else
            useradd -m -g finn -s /bin/bash finn
        fi
        if [ "${FINN_MANAGED:-0}" = 1 ]; then
            # The profile sets the per-device password over stdin after the
            # installed services have passed their checks.
            passwd -l finn
        else
            PW="${FINN_PASSWORD:-}"
            if [ -z "$PW" ]; then
                PW="$(head -c 12 /dev/urandom | base64 | tr -d '\n')"
            fi
            case "$PW" in
                *:*|*$'\n'*) echo "error: the password may not contain ':' or a newline" >&2; exit 1 ;;
            esac
            printf 'finn:%s\n' "$PW" | chpasswd
        fi
        passwd -l root
    fi
    rm -f /etc/sudoers.d/wheel /etc/sudoers.d/finn
    printf '%%wheel ALL=(ALL:ALL) ALL\n' > /etc/sudoers.d/10-wheel
    chmod 0440 /etc/sudoers.d/10-wheel
    printf '%%finn ALL=(root) NOPASSWD: /usr/local/bin/finn-display --commit-reported\n' > /etc/sudoers.d/finn-display
    chmod 0440 /etc/sudoers.d/finn-display
    if [ ! -f /var/lib/finn/oobe_complete ] && [ "${FINN_MANAGED:-0}" != 1 ]; then
        printf 'finn ALL=(root) NOPASSWD: /usr/local/libexec/finn-oobe-apply\n' > /etc/sudoers.d/finn-oobe
        chmod 0440 /etc/sudoers.d/finn-oobe
    fi

    step "services"
    mkdir -p /etc/polkit-1/rules.d
    get /etc/polkit-1/rules.d/50-finn-network.rules base/airootfs/etc/polkit-1/rules.d/50-finn-network.rules
    chmod 0644 /etc/polkit-1/rules.d/50-finn-network.rules 2>/dev/null || true
    get /etc/polkit-1/rules.d/50-finn-media.rules base/airootfs/etc/polkit-1/rules.d/50-finn-media.rules
    chmod 0644 /etc/polkit-1/rules.d/50-finn-media.rules 2>/dev/null || true
    get /etc/polkit-1/rules.d/50-finn-power.rules base/airootfs/etc/polkit-1/rules.d/50-finn-power.rules
    chmod 0644 /etc/polkit-1/rules.d/50-finn-power.rules 2>/dev/null || true
    systemctl enable NetworkManager 2>/dev/null || true
    # Older offline images predate the print services.
    if [ -e /usr/lib/systemd/system/cups.socket ]; then
        systemctl enable cups.socket cups.path avahi-daemon.service
    fi
    systemctl enable seatd 2>/dev/null || true
    systemctl enable systemd-timesyncd 2>/dev/null || true
    systemctl enable bluetooth 2>/dev/null ||
        echo "WARN: bluetooth.service is not installed"
    systemctl enable vmtoolsd.service vmware-vmblock-fuse.service 2>/dev/null || true
    systemctl enable vboxservice.service 2>/dev/null || true
    if getent group vboxsf >/dev/null 2>&1; then
        usermod -aG vboxsf finn 2>/dev/null || true
    fi
    mkdir -p /mnt/hgfs
    rm -f /etc/systemd/system/getty@tty1.service.d/autologin.conf
    rmdir /etc/systemd/system/getty@tty1.service.d 2>/dev/null || true
    systemctl enable getty@tty2.service 2>/dev/null ||
        echo "WARN: getty@tty2 could not be enabled; there is no rescue console"

    step "homebrew"
    get /etc/profile.d/homebrew.sh base/airootfs/etc/profile.d/homebrew.sh
    chmod 0644 /etc/profile.d/homebrew.sh 2>/dev/null || true
    BREW_OWNER="finn:finn"
    if [ "$REINSTALL" = 1 ] && [ -f /var/lib/finn/primary_user ]; then
        BREW_PRIMARY="$(tr -d '[:space:]' < /var/lib/finn/primary_user 2>/dev/null || true)"
        if [ -n "$BREW_PRIMARY" ] && id -u "$BREW_PRIMARY" >/dev/null 2>&1; then
            BREW_OWNER="$BREW_PRIMARY:$(id -gn "$BREW_PRIMARY" 2>/dev/null || printf '%s' "$BREW_PRIMARY")"
        fi
    fi
    BREW_HELPER=""
    if [ -x "$SRC/scripts/install-homebrew.sh" ]; then
        BREW_HELPER="$SRC/scripts/install-homebrew.sh"
    elif [ -x /opt/finnos/scripts/install-homebrew.sh ]; then
        BREW_HELPER="/opt/finnos/scripts/install-homebrew.sh"
    fi
    if [ -n "$BREW_HELPER" ] && [ "${FINN_SKIP_HOMEBREW:-0}" != "1" ]; then
        BREW_ARGS=(--owner "$BREW_OWNER" --arch "$CHROOT_ARCH")
        [ "$OFFLINE" = 1 ] && BREW_ARGS+=(--offline)
        "$BREW_HELPER" "${BREW_ARGS[@]}" ||
            echo "WARN: Homebrew setup skipped (offline or unavailable)"
    fi

    step "Fixel Display fonts"
    mkdir -p /usr/share/fonts/OTF
    for f in FixelDisplay-Regular FixelDisplay-Medium FixelDisplay-SemiBold FixelDisplay-Bold; do
        get "/usr/share/fonts/OTF/$f.otf" "assets/fonts/FixelDisplay/$f.otf"
    done
    fc-cache -f >/dev/null 2>&1 || true
    post

    step "the payload: wallpaper, icons, registry"
    mkdir -p /usr/share/finn/wallpaper /usr/share/finn/icons /var/lib/finn /usr/local/bin /etc/ld.so.conf.d
    get /usr/share/finn/wallpaper/default.webp assets/wallpaper/default.webp
    rm -f /usr/share/finn/wallpaper/setup.webp
    get /usr/share/finn/apps.registry assets/apps.registry
    printf 'settings\nfiles\nterminal\nnotes\nstore\nviewer\nmonitor\ncalculator\narchive\ncapture\ndeepsystem\nelaris\n' > /var/lib/finn/installed
    printf '/usr/local/lib\n' > /etc/ld.so.conf.d/finn.conf
    ldconfig 2>/dev/null || true
    if compgen -G "$SRC/assets/icons/shell/*.svg" >/dev/null 2>&1; then
        for f in "$SRC"/assets/icons/shell/*.svg "$SRC"/assets/icons/apps/*.svg; do
            [ -f "$f" ] || continue
            install -D -m644 "$f" "/usr/share/finn/icons/$(basename "$f")"
        done
    else
        for icon in arc avatar battery bluetooth boot-mark chevron-right cursor \
                    display edit-01 expand collapse folder home-09 info internet minus-sign \
                    moon oobe-hi paint-brush power refresh search-01 settings-02 \
                    sidebar-toggle sun-01 sun-03 view-open-windows volume-02 \
                    wifi-02 x; do
            get "/usr/share/finn/icons/$icon.svg" "assets/icons/shell/$icon.svg"
        done
        for icon in app-grid browser chevron-left files library monitor \
                    native-apps notes settings-app store terminal viewer \
                    windows; do
            get "/usr/share/finn/icons/$icon.svg" "assets/icons/apps/$icon.svg"
        done
    fi
    chown -R root:finn /usr/share/finn /var/lib/finn 2>/dev/null || true

    step "the boot splash"
    get /etc/plymouth/plymouthd.conf base/airootfs/etc/plymouth/plymouthd.conf
    get /etc/mkinitcpio.conf base/installed/etc/mkinitcpio.conf
    mkdir -p /usr/share/plymouth/themes/finnos
    for f in finnos.plymouth finnos.script mark.png bar-track.png bar-fill.png bar-cap-l.png bar-cap-r.png; do
        get "/usr/share/plymouth/themes/finnos/$f" \
            "base/airootfs/usr/share/plymouth/themes/finnos/$f"
    done
    systemctl enable plymouth-start.service 2>/dev/null ||
        echo "WARN: plymouth-start.service is not available"

    step "device rules"
    mkdir -p /etc/udev/rules.d
    get /etc/udev/rules.d/60-finn-io.rules base/airootfs/etc/udev/rules.d/60-finn-io.rules
    get /etc/udev/rules.d/90-finn-backlight.rules base/airootfs/etc/udev/rules.d/90-finn-backlight.rules
    get /etc/udev/rules.d/99-finn-pointer.rules base/airootfs/etc/udev/rules.d/99-finn-pointer.rules

    step "the system units"
    get /etc/systemd/system/finn-comp.service base/finn-comp.service
    get /etc/systemd/system/finn-session.service base/finn-session.service
    get /etc/systemd/system/finn-user-runtime.service base/finn-user-runtime.service
    get /etc/systemd/system/finn-shell.service base/finn-shell.service
    get /etc/systemd/system/finn-wallpaper.service base/finn-wallpaper.service
    get /etc/systemd/system/finn-failure.service base/finn-failure.service
    get /etc/systemd/system/finn-recovery.service base/finn-recovery.service
    get /etc/systemd/system/finn-update-check.service base/finn-update-check.service
    get /etc/systemd/system/finn-update-check.timer base/finn-update-check.timer
    get /etc/systemd/system/finn-boot-health.service base/finn-boot-health.service
    get /etc/systemd/system/finn-growfs.service base/finn-growfs.service
    get /etc/systemd/system/finn-login-auth.service base/finn-login-auth.service
    get /etc/systemd/system/finn-greeter.service base/finn-greeter.service
    get /etc/pam.d/finn-login-auth base/airootfs/etc/pam.d/finn-login-auth
    get /usr/share/finn/ota/grub-ab.cfg ota/grub-ab.cfg
    # The OTA trust anchor. finn-update-check.service is disabled by its own
    # ConditionPathExists=/etc/finn/ota/pubkey.pem, so without this file the
    # installed machine never checks a channel. A disc built with no key has
    # neither file and stays honestly unprovisioned.
    if [ -f "$SRC/ota/install-trust-key" ] || [ -f "/opt/finnos/ota/install-trust-key" ]; then
        if [ -f "$SRC/ota/finnos-ota-pubkey.pem" ]; then
            install -Dm644 "$SRC/ota/finnos-ota-pubkey.pem" /etc/finn/ota/pubkey.pem
        elif [ -f /opt/finnos/ota/finnos-ota-pubkey.pem ]; then
            install -Dm644 /opt/finnos/ota/finnos-ota-pubkey.pem /etc/finn/ota/pubkey.pem
        else
            echo "WARN: no OTA public key on this medium; finn-update-check stays disabled"
        fi
    fi
    get /usr/lib/tmpfiles.d/finn.conf base/finn-tmpfiles.conf
    install -d /usr/lib/systemd/system/seatd.service.d
    for rule in systemd/system/seatd.service.d/finn-runtime.conf tmpfiles.d/finn-seatd.conf; do
        get "/usr/lib/$rule" "base/airootfs/usr/lib/$rule"
    done
    systemctl daemon-reload 2>/dev/null || true

    step "the sources & session binaries"
    mkdir -p /opt/finnos
    if [ -d "$SRC" ] && [ "$SRC" != "/opt/finnos" ]; then
        tar -C "$SRC" -cf - . | tar -C /opt/finnos -xf -
        chown -R finn:finn /opt/finnos 2>/dev/null || true
        echo "SOURCES=installed"
    elif [ -d /opt/finnos/src ]; then
        echo "SOURCES=present"
    elif [ "$OFFLINE" = 0 ] && [ -n "$HOST" ] && curl -sfLo /tmp/finnos.tar.gz "$HOST/finnos.tar.gz"; then
        tar -C /opt/finnos -xzf /tmp/finnos.tar.gz
        chown -R finn:finn /opt/finnos 2>/dev/null || true
        echo "SOURCES=installed"
    else
        echo "WARN: sources not copied; using pre-installed binaries if present"
    fi

    # Fast offline path: if FinnOS session binaries are already pre-built in the
    # offline image, skip the multi-minute chroot compilation!
    for binpath in /usr/local/bin/* /usr/local/libexec/*; do
        [ -f "$binpath" ] && [ ! -L "$binpath" ] && chmod 755 "$binpath" 2>/dev/null || true
    done
    # The greeter account, before anything enables a unit that runs as it. The
    # live medium gets it from sysusers.d; an installed machine has no
    # systemd-sysusers run over that file, so it is created here.
    getent group greeter >/dev/null 2>&1 || groupadd -r greeter
    id greeter >/dev/null 2>&1 ||
        useradd -r -g greeter -G finn -d /var/lib/finn-greeter -s /usr/sbin/nologin greeter

    SHELL_STATE=missing
    if [ -x /usr/local/bin/finn-comp ] && [ -x /usr/local/bin/finn-session ] &&
       [ -x /usr/local/bin/finn-shell ] && [ -x /usr/local/bin/finn-wallpaper ]; then
        SHELL_STATE=installed
        echo "SHELL=prebuilt-installed"
    elif [ -d /opt/finnos ]; then
        cd /opt/finnos
        rm -rf build
        JOBS="$(nproc 2>/dev/null || echo 2)"
        MEM_KB="$(awk '/MemTotal:/ {print $2; exit}' /proc/meminfo 2>/dev/null || echo 0)"
        if [ "${MEM_KB:-0}" -gt 0 ]; then
            MAX_MEM_JOBS=$(( MEM_KB / 1500000 ))
            [ "$MAX_MEM_JOBS" -lt 1 ] && MAX_MEM_JOBS=1
            [ "$JOBS" -gt "$MAX_MEM_JOBS" ] && JOBS="$MAX_MEM_JOBS"
        fi
        echo "building FinnOS from /opt/finnos with $JOBS parallel job(s)..."
        rc=0
        make -j"$JOBS" \
            CMAKE_FLAGS="-DCMAKE_BUILD_TYPE=Release -DQT_NO_PRIVATE_MODULE_WARNING=ON -DFINN_STRICT_WARNINGS=OFF" \
            >/tmp/finn-build.log 2>&1 || rc=$?
        if [ "$rc" -eq 0 ]; then
            make install >>/tmp/finn-build.log 2>&1 || rc=$?
        fi
        if [ "$rc" -eq 0 ] && [ -x /usr/local/bin/finn-comp ] &&
           [ -x /usr/local/bin/finn-session ] && [ -x /usr/local/bin/finn-shell ] &&
           [ -x /usr/local/bin/finn-wallpaper ]; then
            SHELL_STATE=installed
            echo "SHELL=installed"
        else
            echo "WARN: the build or install failed; see /tmp/finn-build.log"
            tail -30 /tmp/finn-build.log 2>/dev/null || true
        fi
    fi
    chown -R finn:finn /opt/finnos 2>/dev/null || true

    if [ "$SHELL_STATE" = installed ]; then
        mkdir -p /var/lib/systemd/linger
        touch /var/lib/systemd/linger/finn
        systemctl enable finn-comp finn-session finn-shell finn-wallpaper
        # The two login units are enabled only when their own binary exists: a
        # unit whose ExecStart is missing fails at every boot, so an unscoped
        # enable would turn a working desktop into a failure screen. Until
        # finn-greeter is built, this machine boots the provisioning session,
        # which the session units' own ExecCondition still allows before OOBE.
        login_units=""
        if [ -x /usr/local/libexec/finn-login-auth ]; then
            if systemctl enable finn-login-auth; then
                login_units="finn-login-auth"
            else
                echo "WARN: could not enable finn-login-auth" >&2
            fi
        else
            echo "WARN: finn-login-auth not enabled: /usr/local/libexec/finn-login-auth is missing" >&2
        fi
        if [ -x /usr/local/bin/finn-greeter ]; then
            if systemctl enable finn-greeter; then
                login_units="${login_units:+$login_units }finn-greeter"
            else
                echo "WARN: could not enable finn-greeter" >&2
            fi
        else
            echo "WARN: finn-greeter not enabled: /usr/local/bin/finn-greeter is missing" >&2
        fi
        if [ -x /usr/local/bin/recovery-mode ]; then
            systemctl enable finn-recovery.service 2>/dev/null || true
        fi
        install_update_client "$SRC/src/ota" /usr/local/bin
        if [ -x /usr/local/bin/finn-update ]; then
            systemctl enable finn-update-check.timer
            systemctl reenable finn-boot-health.service
            [ -x /usr/local/libexec/finn-growfs ] && systemctl enable finn-growfs.service 2>/dev/null || true
        fi
        systemctl set-default graphical.target
        for unit in finn-comp finn-session finn-shell finn-wallpaper \
                    $login_units; do
            [ -e "/etc/systemd/system/graphical.target.wants/$unit.service" ] ||
                { echo "error: $unit was not enabled for graphical.target" >&2; exit 1; }
        done
        echo "SESSION=enabled"
    else
        echo "SESSION=not-enabled: the session binaries are missing"
    fi
    post
else
    SHELL_STATE=installed
fi

finish_install() {
    post
    echo
    if [ "$SHELL_STATE" != installed ]; then
        echo "FINN_CHROOT_FAILED: the compositor is not installed; the machine boots to a login console"
        exit 1
    fi
    credentials
    echo "FINN_CHROOT_COMPLETE"
}

# The signed UKI already contains its kernel, initramfs and root UUID.
# A bootctl or GRUB install here would replace shim with an unsigned loader.
if [ -n "${FINN_SECURE_ROOT_UUID:-}" ]; then
    step "signed UEFI system"
    [ "$ROOTUUID" = "$FINN_SECURE_ROOT_UUID" ] && [ -s /boot/EFI/BOOT/BOOTX64.EFI ] &&
        [ -s /boot/EFI/BOOT/grubx64.efi ] && [ -s /boot/EFI/BOOT/mmx64.efi ] ||
        { echo "error: incomplete signed boot files" >&2; exit 1; }
    echo "BOOTLOADER=shim-uki"
    finish_install
    exit 0
fi

# ── Initramfs + Universal Dual-Boot Bootloader Setup ─────────────────────────
step "initramfs + bootloader"
t2_args=""
if [ -f /usr/share/finn/t2/linux-t2.preset ]; then
    # Reinstall preserves /etc, but the kernel and its preset must come
    # from the same offline image. Refuse competing owners of /boot.
    if [ "$(uname -m)" != x86_64 ] || [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        echo "error: the Intel T2 profile requires a single x86_64 system slot" >&2
        exit 1
    fi
    # A query for "linux" also succeeds for linux-t2 via its provides field.
    pacman -Qq | /usr/local/bin/finn-macbook-setup t2-boot --check-packages
    if [ -e /etc/mkinitcpio.d/linux.preset ]; then
        echo "error: a stock linux preset also targets the T2 boot files" >&2
        exit 1
    fi
    install -Dm644 /usr/share/finn/t2/linux-t2.preset /etc/mkinitcpio.d/linux-t2.preset
    # Older recovery images can still repair their original preset. A new
    # payload carries these hooks under /usr so a reinstall restores them too.
    if [ -f /usr/share/finn/t2/95-finn-t2-input ]; then
        /usr/local/bin/finn-macbook-setup t2-boot --preflight </dev/null
        install -Dm755 /usr/share/finn/t2/95-finn-t2-input /etc/initcpio/post/95-finn-t2-input
        install -d -m755 /etc/pacman.d/hooks
        install -m644 /usr/share/finn/t2/{00,99}-finn-t2-boot.hook /etc/pacman.d/hooks/
    fi
    if [ -f /usr/lib/systemd/system/finn-t2-lid.service ]; then
        [ -x /usr/local/libexec/finn-t2-lid ] || { echo "error: missing T2 lid monitor" >&2; exit 1; }
        /usr/local/bin/finn-macbook-setup t2-boot --install-lid /
        systemctl enable finn-t2-lid.service
    fi
    # A separate recovery drive may have supplied its own generic kernel.
    t2_kernel="$(pacman -Qlq linux-t2 | awk '/^\/usr\/lib\/modules\/[^\/]+\/vmlinuz$/')"
    [ -f "$t2_kernel" ] || { echo "error: missing or ambiguous T2 kernel" >&2; exit 1; }
    install -m644 "$t2_kernel" /boot/vmlinuz-linux
    t2_args=" $(/usr/local/bin/finn-macbook-setup t2-boot --params)"
fi
mkinitcpio -P 2>&1 | tail -5
if [ ! -f /boot/vmlinuz-linux ] && [ -f /boot/Image ]; then
    install -m 644 /boot/Image /boot/vmlinuz-linux
fi
[ -f /boot/vmlinuz-linux ] || { echo "error: no kernel in /boot" >&2; exit 1; }
[ -f /boot/initramfs-linux.img ] || { echo "error: no initramfs in /boot" >&2; exit 1; }
if [ -n "$t2_args" ]; then
    lsinitcpio /boot/initramfs-linux.img | /usr/local/bin/finn-macbook-setup t2-boot --check
fi
ls -la /boot/

serial_args=""
serial_port=""
if [ "${FINN_SERIAL:-0}" = 1 ]; then
    if [ "$(uname -m)" = 'aarch64' ]; then
        serial_port="ttyAMA0"
        serial_args=" console=ttyAMA0,115200 console=tty0"
        systemctl enable serial-getty@ttyAMA0.service 2>/dev/null ||
            echo "WARN: serial-getty@ttyAMA0 could not be enabled"
    else
        serial_port="ttyS0"
        serial_args=" console=ttyS0,115200 console=tty0"
        systemctl enable serial-getty@ttyS0.service 2>/dev/null ||
            echo "WARN: serial-getty@ttyS0 could not be enabled"
    fi
    echo "SERIAL=console"
else
    echo "SERIAL=none"
fi

mkdir -p /etc/default /etc/grub.d
# On a GRUB-backed machine GRUB is only the low-level chainloader. Its menu is
# hidden so the machine boots straight into FinnOS, the way macOS boots without
# a boot menu; holding Shift at power-on reveals the menu when Recovery is
# needed. The visible recovery environment is FinnOS Recovery Mode (the
# macOS-inspired recovery session), reached from the Recovery entry below.
# Enable os-prober so dual-booting with Windows, macOS, or any Linux distro
# automatically registers their entries in GRUB as well!
cat > /etc/default/grub <<EOF
GRUB_DEFAULT=0
GRUB_TIMEOUT=1
GRUB_TIMEOUT_STYLE=hidden
GRUB_DISTRIBUTOR="FinnOS"
GRUB_CMDLINE_LINUX_DEFAULT="quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3$serial_args$t2_args"
GRUB_DISABLE_OS_PROBER=false
EOF

if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
    install -d /etc/grub.d /boot/grub /boot/finnos/a
    # The update client will stage B's kernel and initramfs with its root.
    cp /boot/vmlinuz-linux /boot/finnos/a/vmlinuz
    cp /boot/initramfs-linux.img /boot/finnos/a/initramfs.img
    if [ -f /usr/share/finn/ota/grub-ab.cfg ]; then
        cat > /etc/grub.d/09_finnos_ab <<'ABEOF'
#!/bin/sh
cat /usr/share/finn/ota/grub-ab.cfg
ABEOF
        chmod 755 /etc/grub.d/09_finnos_ab
        # A fixed-UUID fallback generated by 10_linux could bypass the trial.
        if [ -f /etc/grub.d/10_linux ]; then chmod a-x /etc/grub.d/10_linux; fi
    fi
    if command -v grub-editenv >/dev/null 2>&1; then
        [ -f /boot/grub/grubenv ] || grub-editenv /boot/grub/grubenv create
        SLOT_VER="$(cat /usr/share/finn/version)"
        [ -n "$SLOT_VER" ] || { echo "error: missing installed version" >&2; exit 1; }
        # finn_show_slots=0: a normal boot shows one "FinnOS Linux" entry. The
        # slot entries appear while a trial boot is in flight, or when asked
        # for from Recovery Mode.
        grub-editenv /boot/grub/grubenv set finn_active_slot=a finn_tries_left=0 finn_show_slots=0 \
            "finn_version_a=$SLOT_VER" "finn_serial=$serial_port"
    fi
fi

# Detect where the ESP is mounted (/boot vs /boot/efi) and firmware mode.
ESP_MOUNT="${FINN_ESP_MOUNT:-}"
if [ -z "$ESP_MOUNT" ]; then
    if [ "$(findmnt -no FSTYPE /boot/efi 2>/dev/null || true)" = "vfat" ]; then
        ESP_MOUNT="/boot/efi"
    elif [ "$(findmnt -no FSTYPE /boot 2>/dev/null || true)" = "vfat" ]; then
        ESP_MOUNT="/boot"
    fi
fi

# The kernel lives on the ESP only when it is mounted directly at /boot.
# Recovery still mounts the original root, whose modules change with slot A.
recovery_uuid="$ROOTUUID"
recovery_kernel=/boot/vmlinuz-linux
recovery_initrd=/boot/initramfs-linux.img
if [ "$ESP_MOUNT" = /boot ]; then
    recovery_uuid="$(blkid -s UUID -o value "$(findmnt -nro SOURCE -M /boot)")"
    [ -n "$recovery_uuid" ] || { echo "error: missing boot filesystem UUID" >&2; exit 1; }
    recovery_kernel=/vmlinuz-linux
    recovery_initrd=/initramfs-linux.img
    if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        recovery_kernel=/finnos/a/vmlinuz
        recovery_initrd=/finnos/a/initramfs.img
    fi
fi

# Generate deterministic dual-boot custom GRUB entries (Windows Boot Manager,
# macOS, and FinnOS Recovery) so dual-boot entries ALWAYS appear even when
# os-prober cannot run inside a chroot.
cat > /etc/grub.d/40_finnos_dualboot <<'EOF'
#!/bin/sh
exec tail -n +3 $0
EOF
chmod 755 /etc/grub.d/40_finnos_dualboot
cat >> /etc/grub.d/40_finnos_dualboot <<EOF
menuentry "Recovery" {
    search --no-floppy --fs-uuid --set=root $recovery_uuid
    linux $recovery_kernel root=UUID=$ROOTUUID rw finn.recovery quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3$serial_args$t2_args
    initrd $recovery_initrd
}
EOF
if [ -n "$ESP_MOUNT" ] && [ -f "${ESP_MOUNT}/EFI/Microsoft/Boot/bootmgfw.efi" ]; then
    ESP_UUID="$(findmnt -no UUID "$ESP_MOUNT" 2>/dev/null || true)"
    cat >> /etc/grub.d/40_finnos_dualboot <<EOF
menuentry "Windows Boot Manager" {
    insmod part_gpt
    insmod fat
    search --no-floppy --fs-uuid --set=root ${ESP_UUID}
    chainloader /EFI/Microsoft/Boot/bootmgfw.efi
}
EOF
fi
if [ -n "$ESP_MOUNT" ] && { [ -f "${ESP_MOUNT}/System/Library/CoreServices/boot.efi" ] || [ -f "${ESP_MOUNT}/EFI/Apple/Boot/boot.efi" ]; }; then
    ESP_UUID="$(findmnt -no UUID "$ESP_MOUNT" 2>/dev/null || true)"
    APPLE_EFI="/EFI/Apple/Boot/boot.efi"
    [ -f "${ESP_MOUNT}/System/Library/CoreServices/boot.efi" ] && APPLE_EFI="/System/Library/CoreServices/boot.efi"
    cat >> /etc/grub.d/40_finnos_dualboot <<EOF
menuentry "macOS" {
    insmod part_gpt
    insmod fat
    search --no-floppy --fs-uuid --set=root ${ESP_UUID}
    chainloader ${APPLE_EFI}
}
EOF
fi

efi=0
grub_efi=0
bios=0
firmware="${FINN_FIRMWARE:?missing target firmware}"
PT_TYPE="$(blkid -p -s PTTYPE -o value "$FINN_DISK")"
case "$(uname -m)" in
    x86_64) EFI_TARGET=x86_64-efi; suffix=x64; fallback=BOOTX64.EFI ;;
    aarch64) EFI_TARGET=arm64-efi; suffix=aa64; fallback=BOOTAA64.EFI ;;
    *) echo "error: unsupported boot architecture" >&2; exit 1 ;;
esac
case "$firmware" in
    bios|uefi) ;;
    *) echo "error: unknown firmware mode" >&2; exit 1 ;;
esac

if [ "$ESP_MOUNT" = "/boot" ] && [ "$PT_TYPE" = gpt ] &&
   command -v bootctl >/dev/null 2>&1 &&
   { bootctl --esp-path=/boot install 2>&1 | tail -5 ||
     bootctl --esp-path=/boot --no-variables install 2>&1 | tail -5; }; then
    loader="/usr/share/finn/boot/finn-boot$suffix.efi"
    if [ -s "$loader" ]; then
        install -Dm644 "$loader" "/boot/EFI/BOOT/$fallback"
        install -Dm644 "$loader" "/boot/EFI/systemd/systemd-boot$suffix.efi"
    fi
    mkdir -p /boot/loader/entries
    if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        printf 'default finnos-a.conf\ntimeout 3\nconsole-mode max\neditor no\nauto-entries yes\nauto-firmware yes\n' > /boot/loader/loader.conf
        printf 'title FinnOS (A)\nlinux /finnos/a/vmlinuz\ninitrd /finnos/a/initramfs.img\noptions root=PARTLABEL=FINNOS_A rw finn.slot=a quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3%s\n' \
            "$serial_args" > /boot/loader/entries/finnos-a.conf
    else
        printf 'default finnos.conf\ntimeout 3\nconsole-mode max\neditor no\nauto-entries yes\nauto-firmware yes\n' > /boot/loader/loader.conf
        printf 'title FinnOS\nlinux /vmlinuz-linux\ninitrd /initramfs-linux.img\noptions root=UUID=%s rw quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3%s\n' \
            "$ROOTUUID" "$serial_args$t2_args" > /boot/loader/entries/finnos.conf
    fi
    printf 'title Recovery\nlinux %s\ninitrd %s\noptions root=UUID=%s rw finn.recovery quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3%s\n' \
        "$recovery_kernel" "$recovery_initrd" "$ROOTUUID" "$serial_args$t2_args" > /boot/loader/entries/finnos-recovery.conf
    if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        grep -Fq 'root=PARTLABEL=FINNOS_A' /boot/loader/entries/finnos-a.conf
    else
        grep -Fq "root=UUID=$ROOTUUID" /boot/loader/entries/finnos.conf
    fi
    efi=1
    echo "BOOTLOADER=systemd-boot"
elif [ -n "$ESP_MOUNT" ] && command -v grub-install >/dev/null 2>&1; then
    # Use the removable path only when it is free. A different OS may
    # already depend on that file when firmware variables are unavailable.
    if grub-install --target="$EFI_TARGET" --efi-directory="$ESP_MOUNT" \
            --bootloader-id=FinnOS 2>&1 | tail -5 ||
       { [ ! -e "$ESP_MOUNT/EFI/BOOT/$fallback" ] &&
         grub-install --target="$EFI_TARGET" --efi-directory="$ESP_MOUNT" \
            --bootloader-id=FinnOS --removable 2>&1 | tail -5; }; then
        efi=1
        grub_efi=1
        echo "BOOTLOADER=grub-efi"
    fi
fi

# Clean GPT installs provide both paths on x86. An existing system's MBR
# must remain untouched during a UEFI-only installation or repair.
if [ "$firmware" = bios ] ||
   { [ "${FINN_INSTALL_MODE:-}" = clean ] && [ "$PT_TYPE" = gpt ] && [ -z "$t2_args" ]; }; then
    if [ "$EFI_TARGET" = x86_64-efi ] && command -v grub-install >/dev/null 2>&1 &&
       grub-install --target=i386-pc --recheck "$FINN_DISK" 2>&1 | tail -5; then
        bios=1
        echo "BOOTLOADER=grub-bios"
    fi
fi

if [ "$firmware" = uefi ] && [ "$efi" != 1 ]; then
    echo "error: could not install the requested UEFI bootloader" >&2
    exit 1
fi
if [ "$firmware" = bios ] && [ "$bios" != 1 ]; then
    echo "error: could not install the requested BIOS bootloader" >&2
    exit 1
fi

if [ "$bios" = 1 ] || [ "$grub_efi" = 1 ]; then
    mkdir -p /boot/grub
    grub-mkconfig -o /boot/grub/grub.cfg 2>&1 | tail -5 ||
        { echo "error: grub-mkconfig failed" >&2; exit 1; }
    if [ "${FINN_AB_SLOTS:-0}" = 1 ]; then
        grep -Fq 'root=PARTLABEL=$finnos_root_slot' /boot/grub/grub.cfg &&
            grep -Fq 'root=PARTLABEL=FINNOS_A' /boot/grub/grub.cfg &&
            grep -Fq 'root=PARTLABEL=FINNOS_B' /boot/grub/grub.cfg ||
            { echo "error: GRUB lacks the A/B boot menu" >&2; exit 1; }
    else
        grep -Fq "root=UUID=$ROOTUUID" /boot/grub/grub.cfg ||
            { echo "error: GRUB does not name the selected root" >&2; exit 1; }
    fi
fi

finish_install
