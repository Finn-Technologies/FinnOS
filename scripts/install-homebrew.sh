#!/bin/bash
# Preinstall and configure Homebrew at its canonical Linux prefix
# (/home/linuxbrew/.linuxbrew) for FinnOS on x86_64 and aarch64.
#
#   scripts/install-homebrew.sh                      install into /
#   scripts/install-homebrew.sh --dest <rootfs>      stage into an ISO rootfs
#   scripts/install-homebrew.sh --offline --owner finn:finn
#                                                    repair permissions/shell wiring offline
#
# Canonical /home/linuxbrew/.linuxbrew is required on both x86_64 and aarch64
# Linux so Homebrew can install precompiled binary bottles without compiling
# from source. Because Homebrew's upstream install.sh refuses root (which ISO
# builds, base/setup.sh, and arch-chroot run as), this helper lays out the
# official prefix directly and bootstraps Homebrew's portable Ruby as an
# unprivileged user.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(dirname "$HERE")"

DEST="/"
OWNER=""
ARCH=""
OFFLINE=0
SKIP_RUBY=0
REQUIRE=0
REPO_URL="${FINN_HOMEBREW_REPO:-https://github.com/Homebrew/brew}"
SRC_OVERRIDE="${FINN_HOMEBREW_SRC:-}"

usage() {
    cat <<'EOF'
usage: install-homebrew.sh [options]

  --dest <root>        Target filesystem root (default: /)
  --owner <user[:grp]> Ownership to apply to /home/linuxbrew (default: auto on /)
  --arch <arch>        Target architecture: x86_64 or aarch64 (default: uname -m)
  --offline            Never access the network; wire/repair an existing prefix only
  --skip-ruby          Skip bootstrapping Homebrew portable-ruby
  --require            Exit non-zero if Homebrew is missing or cannot be bootstrapped
  -h, --help           Show this help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dest)      [ $# -ge 2 ] || { echo "error: --dest needs a path" >&2; exit 2; }; DEST="$2"; shift 2 ;;
        --dest=*)    DEST="${1#*=}"; shift ;;
        --owner)     [ $# -ge 2 ] || { echo "error: --owner needs user[:group]" >&2; exit 2; }; OWNER="$2"; shift 2 ;;
        --owner=*)   OWNER="${1#*=}"; shift ;;
        --arch)      [ $# -ge 2 ] || { echo "error: --arch needs an arch" >&2; exit 2; }; ARCH="$2"; shift 2 ;;
        --arch=*)    ARCH="${1#*=}"; shift ;;
        --offline)   OFFLINE=1; shift ;;
        --skip-ruby) SKIP_RUBY=1; shift ;;
        --require)   REQUIRE=1; shift ;;
        -h|--help)   usage; exit 0 ;;
        *)           echo "error: unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

say()  { printf '==> homebrew: %s\n' "$*"; }
warn() { printf 'warning: homebrew: %s\n' "$*" >&2; }
die()  { printf 'error: homebrew: %s\n' "$*" >&2; exit 1; }

if [ -z "$ARCH" ]; then
    ARCH="$(uname -m)"
fi
case "$ARCH" in
    x86_64) ARCH="x86_64" ;;
    aarch64|arm64) ARCH="aarch64" ;;
    *) die "unsupported architecture: $ARCH (Homebrew on Linux requires x86_64 or aarch64)" ;;
esac

DEST="${DEST%/}"
[ -n "$DEST" ] || DEST="/"

rpath() {
    local rel="${1#/}"
    if [ "$DEST" = "/" ]; then
        printf '/%s' "$rel"
    else
        printf '%s/%s' "$DEST" "$rel"
    fi
}

BREW_HOME="$(rpath /home/linuxbrew)"
BREW_PREFIX="$BREW_HOME/.linuxbrew"
BREW_REPO="$BREW_PREFIX/Homebrew"

WORK_TMP=""
cleanup() {
    if [ -n "$WORK_TMP" ] && [ -d "$WORK_TMP" ]; then
        chmod -R u+rwX "$WORK_TMP" 2>/dev/null || true
        rm -rf "$WORK_TMP" 2>/dev/null || true
    fi
}
trap cleanup EXIT

wire_shell_env() {
    local profile_src="$ROOT/base/airootfs/etc/profile.d/homebrew.sh"
    local profile_dst
    profile_dst="$(rpath /etc/profile.d/homebrew.sh)"
    if [ -f "$profile_src" ]; then
        local src_real dst_dir dst_real=""
        src_real="$(cd "$(dirname "$profile_src")" && pwd)/$(basename "$profile_src")"
        dst_dir="$(dirname "$profile_dst")"
        mkdir -p "$dst_dir"
        if [ -e "$profile_dst" ]; then
            dst_real="$(cd "$dst_dir" && pwd)/$(basename "$profile_dst")"
        fi
        if [ "$src_real" != "$dst_real" ]; then
            install -m 0644 "$profile_src" "$profile_dst"
        fi
    fi

    # Interactive non-login shells (e.g. Terminal launching `bash -i`) read
    # /etc/bash.bashrc rather than /etc/profile.d/*.sh. Only append when the
    # distro's /etc/bash.bashrc already exists so ISO airootfs staging never
    # shadows the upstream bash package's own file.
    local rc_file
    for rc_file in "$(rpath /etc/bash.bashrc)" "$(rpath /etc/zsh/zshrc)"; do
        if [ -f "$rc_file" ] && ! grep -qF '/etc/profile.d/homebrew.sh' "$rc_file"; then
            cat >> "$rc_file" <<'EOF'

# FinnOS preinstalled Homebrew shell environment
if [ -r /etc/profile.d/homebrew.sh ]; then
    . /etc/profile.d/homebrew.sh
fi
EOF
        fi
    done
}

# Always wire the guarded shell profile first; it stays inert if Homebrew is absent.
wire_shell_env

ensure_prefix_dirs() {
    mkdir -p "$BREW_HOME" \
        "$BREW_PREFIX/bin" \
        "$BREW_PREFIX/etc" \
        "$BREW_PREFIX/include" \
        "$BREW_PREFIX/lib" \
        "$BREW_PREFIX/sbin" \
        "$BREW_PREFIX/share/applications" \
        "$BREW_PREFIX/share/icons" \
        "$BREW_PREFIX/share/zsh/site-functions" \
        "$BREW_PREFIX/var/homebrew/linked" \
        "$BREW_PREFIX/opt" \
        "$BREW_PREFIX/Cellar" \
        "$BREW_PREFIX/Caskroom" \
        "$BREW_PREFIX/Frameworks"
    chmod 0755 "$BREW_HOME" "$BREW_PREFIX"
}

if [ -f "$BREW_REPO/bin/brew" ]; then
    say "reusing existing installation at $BREW_PREFIX"
    ensure_prefix_dirs
elif [ -n "$SRC_OVERRIDE" ]; then
    ensure_prefix_dirs
    if [ -f "$SRC_OVERRIDE/Homebrew/bin/brew" ]; then
        say "staging from local prefix $SRC_OVERRIDE"
        cp -a "$SRC_OVERRIDE/." "$BREW_PREFIX/"
    elif [ -f "$SRC_OVERRIDE/bin/brew" ]; then
        say "staging from local repository $SRC_OVERRIDE"
        rm -rf "$BREW_REPO"
        if [ -d "$SRC_OVERRIDE/.git" ] && command -v git >/dev/null 2>&1; then
            git clone --depth=1 "$SRC_OVERRIDE" "$BREW_REPO"
        else
            mkdir -p "$BREW_REPO"
            cp -a "$SRC_OVERRIDE/." "$BREW_REPO/"
        fi
    else
        die "FINN_HOMEBREW_SRC=$SRC_OVERRIDE does not contain bin/brew or Homebrew/bin/brew"
    fi
elif [ "$OFFLINE" = 1 ]; then
    if [ "$REQUIRE" = 1 ]; then
        die "not present at $BREW_PREFIX in offline mode"
    fi
    warn "not present at $BREW_PREFIX in offline mode; skipping network clone"
    exit 0
else
    command -v git >/dev/null 2>&1 || {
        if [ "$REQUIRE" = 1 ]; then die "git is required to preinstall Homebrew"; fi
        warn "git is missing; skipping Homebrew preinstall"
        exit 0
    }
    ensure_prefix_dirs
    WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/finn-homebrew.XXXXXX")"
    say "cloning $REPO_URL into $BREW_REPO"
    if git clone --depth=1 "$REPO_URL" "$WORK_TMP/Homebrew"; then
        rm -rf "$BREW_REPO"
        mv "$WORK_TMP/Homebrew" "$BREW_REPO"
    else
        if [ "$REQUIRE" = 1 ]; then
            die "failed to clone $REPO_URL"
        fi
        warn "could not clone $REPO_URL (offline or unreachable); skipping Homebrew preinstall"
        exit 0
    fi
fi

# Canonical symlink and executable bit (required after unsquashfs/mkarchiso copies).
# Leave Library/Homebrew/brew.sh at its tracked mode (0644) because bin/brew
# sources it and changing its mode would dirty the Homebrew git working tree.
chmod 0755 "$BREW_REPO/bin/brew"
ln -sf ../Homebrew/bin/brew "$BREW_PREFIX/bin/brew"

# Determine target ownership on a live/installed root filesystem.
if [ -z "$OWNER" ] && [ "$DEST" = "/" ] && [ "${EUID:-$(id -u)}" -eq 0 ]; then
    PRIMARY_USER=""
    if [ -f /var/lib/finn/primary_user ]; then
        PRIMARY_USER="$(tr -d '[:space:]' < /var/lib/finn/primary_user 2>/dev/null || true)"
    fi
    if [ -n "$PRIMARY_USER" ] && id -u "$PRIMARY_USER" >/dev/null 2>&1; then
        OWNER="$PRIMARY_USER:$(id -gn "$PRIMARY_USER" 2>/dev/null || printf '%s' "$PRIMARY_USER")"
    elif id -u finn >/dev/null 2>&1; then
        OWNER="finn:$(id -gn finn 2>/dev/null || printf 'finn')"
    fi
fi

# Bootstrap Homebrew's relocatable Portable Ruby on matching-arch Linux hosts
# so `brew --version` and offline operations work immediately on first boot.
HOST_ARCH="$(uname -m)"
[ "$HOST_ARCH" = "arm64" ] && HOST_ARCH="aarch64"
if [ "$OFFLINE" = 0 ] && [ "$SKIP_RUBY" = 0 ] &&
   [ "$(uname -s)" = "Linux" ] && [ "$HOST_ARCH" = "$ARCH" ] &&
   [ ! -x "$BREW_REPO/Library/Homebrew/vendor/portable-ruby/current/bin/ruby" ]; then
    [ -n "$WORK_TMP" ] || WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/finn-homebrew.XXXXXX")"
    BREW_TMP_HOME="$WORK_TMP/home"
    BREW_TMP_CACHE="$WORK_TMP/cache"
    mkdir -p "$BREW_TMP_HOME" "$BREW_TMP_CACHE"
    chmod 0755 "$WORK_TMP" "$BREW_TMP_HOME" "$BREW_TMP_CACHE"

    say "bootstrapping Homebrew portable-ruby ($ARCH)"
    bootstrap_rc=0
    if [ "${EUID:-$(id -u)}" -eq 0 ]; then
        RUN_USER=""
        if [ -n "$OWNER" ]; then
            cand="${OWNER%%:*}"
            if [ "$cand" != "root" ] && id -u "$cand" >/dev/null 2>&1; then
                RUN_USER="$cand"
            fi
        fi
        if [ -z "$RUN_USER" ] && id -u finn >/dev/null 2>&1; then
            RUN_USER="finn"
        elif [ -z "$RUN_USER" ] && id -u nobody >/dev/null 2>&1; then
            RUN_USER="nobody"
        fi
        if [ -n "$RUN_USER" ]; then
            chown -R "$RUN_USER" "$BREW_PREFIX" "$BREW_TMP_HOME" "$BREW_TMP_CACHE"
            # Ensure parent directories under --dest (e.g. mktemp -d 0700 workdir)
            # are traversable by RUN_USER; otherwise bootstrap inside WORK_TMP
            # and copy the portable-ruby vendor tree back into BREW_REPO.
            BOOTSTRAP_PREFIX="$BREW_PREFIX"
            USING_TMP_PREFIX=0
            if [ "$DEST" != "/" ]; then
                can_exec=0
                if command -v runuser >/dev/null 2>&1; then
                    runuser -u "$RUN_USER" -- test -x "$BREW_PREFIX/bin/brew" && can_exec=1 || true
                else
                    su -s /bin/bash "$RUN_USER" -c "test -x '$BREW_PREFIX/bin/brew'" && can_exec=1 || true
                fi
                if [ "$can_exec" = 0 ]; then
                    BOOTSTRAP_PREFIX="$WORK_TMP/prefix"
                    mkdir -p "$BOOTSTRAP_PREFIX/bin"
                    cp -a "$BREW_REPO" "$BOOTSTRAP_PREFIX/Homebrew"
                    ln -sf ../Homebrew/bin/brew "$BOOTSTRAP_PREFIX/bin/brew"
                    chown -R "$RUN_USER" "$BOOTSTRAP_PREFIX"
                    USING_TMP_PREFIX=1
                fi
            fi
            if command -v runuser >/dev/null 2>&1; then
                runuser -u "$RUN_USER" -- env \
                    HOME="$BREW_TMP_HOME" \
                    HOMEBREW_CACHE="$BREW_TMP_CACHE" \
                    HOMEBREW_NO_ANALYTICS=1 \
                    HOMEBREW_NO_AUTO_UPDATE=1 \
                    HOMEBREW_NO_ENV_HINTS=1 \
                    "$BOOTSTRAP_PREFIX/bin/brew" config >/dev/null || bootstrap_rc=$?
            else
                su -s /bin/bash "$RUN_USER" -c \
                    "HOME='$BREW_TMP_HOME' HOMEBREW_CACHE='$BREW_TMP_CACHE' HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_ENV_HINTS=1 '$BOOTSTRAP_PREFIX/bin/brew' config >/dev/null" \
                    || bootstrap_rc=$?
            fi
            if [ "$bootstrap_rc" -eq 0 ] && [ "$USING_TMP_PREFIX" = 1 ] &&
               [ -d "$BOOTSTRAP_PREFIX/Homebrew/Library/Homebrew/vendor/portable-ruby" ]; then
                mkdir -p "$BREW_REPO/Library/Homebrew/vendor"
                rm -rf "$BREW_REPO/Library/Homebrew/vendor/portable-ruby"
                cp -a "$BOOTSTRAP_PREFIX/Homebrew/Library/Homebrew/vendor/portable-ruby" \
                    "$BREW_REPO/Library/Homebrew/vendor/portable-ruby"
            fi
        else
            warn "no unprivileged user available to bootstrap portable-ruby as root"
            bootstrap_rc=1
        fi
    else
        env \
            HOME="$BREW_TMP_HOME" \
            HOMEBREW_CACHE="$BREW_TMP_CACHE" \
            HOMEBREW_NO_ANALYTICS=1 \
            HOMEBREW_NO_AUTO_UPDATE=1 \
            HOMEBREW_NO_ENV_HINTS=1 \
            "$BREW_PREFIX/bin/brew" config >/dev/null || bootstrap_rc=$?
    fi

    if [ "$bootstrap_rc" -ne 0 ]; then
        if [ "$REQUIRE" = 1 ]; then
            die "portable-ruby bootstrap failed (exit $bootstrap_rc)"
        fi
        warn "portable-ruby bootstrap skipped or failed (will download on first online brew run)"
    fi
fi

# Apply final ownership. During ISO staging (--dest != /) keep root ownership
# because mkarchiso resets ownership and finn-chroot/finn-oobe-apply hand off
# ownership to the installed machine's primary user.
if [ -n "$OWNER" ] && [ "${EUID:-$(id -u)}" -eq 0 ]; then
    chown -R "$OWNER" "$BREW_HOME"
elif [ "$DEST" != "/" ] && [ "${EUID:-$(id -u)}" -eq 0 ]; then
    chown -R 0:0 "$BREW_HOME"
fi

say "ready at $BREW_PREFIX"
