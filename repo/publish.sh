#!/bin/bash
# Publish signed FinnOS packages into a pacman repository layout and optionally
# sync to a remote mirror with rsync.
#
#   repo/publish.sh --arch x86_64 --gpg-key <FPR> [--repo-dir <dir>] \
#                   [--rsync user@host:/srv/http/repo/] pkg1.pkg.tar.zst ...
#
# Repository layout produced:
#   <repo-dir>/finnos/os/<arch>/
#     finnos.db.tar.zst (+ .sig, finnos.db symlink)
#     finnos.files.tar.zst (+ .sig, finnos.files symlink)
#     <pkgname>-<pkgver>-<pkgrel>-<arch>.pkg.tar.zst (+ .sig)
set -euo pipefail

DEFAULT_REPO_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/finnos/repo"
REPO_DIR="${FINN_REPO_DIR:-$DEFAULT_REPO_DIR}"
ARCH=""
GPG_KEY="${FINN_GPG_KEY:-}"
GNUPGHOME_ARG="${GNUPGHOME:-}"
RSYNC_DEST=""
RESIGN=0
DRY_RUN=0
PKGS=()

usage() {
    cat <<EOF
usage: publish.sh [options] <pkg.pkg.tar.zst>...

  --arch <x86_64|aarch64>  target repository architecture (required)
  --gpg-key <keyid|fpr>    GPG signing key fingerprint or ID (or FINN_GPG_KEY)
  --gnupghome <dir>        GnuPG home containing the signing key
  --repo-dir <dir>         local staging root (default: $DEFAULT_REPO_DIR)
  --rsync <target>         optional rsync destination (e.g. deploy@host:/srv/repo/)
  --re-sign                overwrite existing .sig files on package tarballs
  --dry-run                validate inputs and print planned commands
  -h, --help               show this help
EOF
}

die() { echo "error: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --arch)
            [ $# -ge 2 ] || die "--arch requires x86_64 or aarch64"
            ARCH="$2"
            shift 2
            ;;
        --gpg-key)
            [ $# -ge 2 ] || die "--gpg-key requires a key fingerprint or ID"
            GPG_KEY="$2"
            shift 2
            ;;
        --gnupghome)
            [ $# -ge 2 ] || die "--gnupghome requires a directory"
            GNUPGHOME_ARG="$2"
            shift 2
            ;;
        --repo-dir)
            [ $# -ge 2 ] || die "--repo-dir requires a directory"
            REPO_DIR="$2"
            shift 2
            ;;
        --rsync)
            [ $# -ge 2 ] || die "--rsync requires a destination"
            RSYNC_DEST="$2"
            shift 2
            ;;
        --re-sign)
            RESIGN=1
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --)
            shift
            PKGS+=("$@")
            break
            ;;
        -*)
            usage >&2
            die "unknown option: $1"
            ;;
        *)
            PKGS+=("$1")
            shift
            ;;
    esac
done

case "$ARCH" in
    x86_64|aarch64) ;;
    *) die "--arch must be x86_64 or aarch64 (got '${ARCH:-empty}')" ;;
esac

[ -n "$GPG_KEY" ] || die "--gpg-key (or FINN_GPG_KEY) is required because [finnos] uses SigLevel = Required"
[ "${#PKGS[@]}" -gt 0 ] || die "at least one .pkg.tar.zst package path is required"

for pkg in "${PKGS[@]}"; do
    [ -f "$pkg" ] || die "package not found: $pkg"
    [[ "${pkg##*/}" =~ ^[[:alnum:]@_+][[:alnum:]@_+.:-]*-($ARCH|any)\.pkg\.tar\.zst$ ]] ||
        die "unexpected package filename (expected $ARCH or any .pkg.tar.zst): $pkg"
done

ARCH_DIR="$REPO_DIR/finnos/os/$ARCH"
DB_PATH="$ARCH_DIR/finnos.db.tar.zst"

if [ "$DRY_RUN" = 1 ]; then
    echo "[dry-run] arch dir:  $ARCH_DIR"
    echo "[dry-run] db path:   $DB_PATH"
    echo "[dry-run] gpg key:   $GPG_KEY"
    for pkg in "${PKGS[@]}"; do
        base="$(basename "$pkg")"
        echo "[dry-run] stage:     $pkg -> $ARCH_DIR/$base"
        echo "[dry-run] sign:      gpg --detach-sign --local-user $GPG_KEY -o $ARCH_DIR/$base.sig $ARCH_DIR/$base"
    done
    echo "[dry-run] index:     repo-add --verify --sign --key $GPG_KEY --include-sigs $DB_PATH ${PKGS[*]##*/}"
    if [ -n "$RSYNC_DEST" ]; then
        echo "[dry-run] sync:      rsync -avz --delete-after --delay-updates $REPO_DIR/finnos/ $RSYNC_DEST"
    fi
    exit 0
fi

for tool in gpg repo-add bsdtar flock realpath; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
done
if [ -n "$RSYNC_DEST" ]; then
    command -v rsync >/dev/null 2>&1 || die "rsync is required when --rsync is set"
fi

if [ -n "$GNUPGHOME_ARG" ]; then
    [ -d "$GNUPGHOME_ARG" ] || die "gnupghome directory does not exist: $GNUPGHOME_ARG"
    export GNUPGHOME="$GNUPGHOME_ARG"
fi

# A key ID can resolve to multiple certificates. Pin the primary fingerprint
# for both package and database verification, including signing subkeys.
[[ "$GPG_KEY" =~ ^[[:xdigit:]]{16,64}$ ]] || die "supply a full fingerprint or long key ID"
fingerprint="$(gpg --batch --with-colons --list-secret-keys "$GPG_KEY" |
    awk -F: '$1=="sec"{primary=1} $1=="fpr" && primary{print $10; primary=0}')"
[[ "$fingerprint" =~ ^[[:xdigit:]]{40,64}$ ]] || die "expected exactly one signing key"

verify() {
    local file="$1"
    [ -s "$file" ] && [ -s "$file.sig" ] || die "missing file or signature for $file"
    gpg --batch --no-auto-key-retrieve --status-fd 1 --verify "$file.sig" "$file" |
        awk -v key="$fingerprint" '
          $1=="[GNUPG:]" && $2=="VALIDSIG" {valid++; if ($3==key || $12==key) matched++}
          $1=="[GNUPG:]" && $2~/^(EXPKEYSIG|EXPSIG|REVKEYSIG|BADSIG|ERRSIG)$/ {bad=1}
          END {exit !(valid==1 && matched==1 && !bad)}
        ' || die "signature verification failed for $file"
}

# Stage privately on the same filesystem. A failed signing command, invalid
# old database, or interrupted update must leave the served tree intact.
REPO_DIR="$(realpath -m "$REPO_DIR")"
ARCH_DIR="$REPO_DIR/finnos/os/$ARCH"
keys="$(realpath -m "${GNUPGHOME:-$HOME/.gnupg}")"
case "$keys/" in "$REPO_DIR/"*) die "keep the signing home outside the publication directory" ;; esac
case "$REPO_DIR/" in "$keys/"*) die "keep the publication directory outside the signing home" ;; esac
for path in "$REPO_DIR/finnos" "$REPO_DIR/finnos/os" "$ARCH_DIR"; do
    [ ! -L "$path" ] || die "refusing symlinked repository path: $path"
done
mkdir -p "$REPO_DIR/finnos/os"
exec 9>"$REPO_DIR/.publish.lock"
flock -n 9 || die "another package publication is running"
stage="$(mktemp -d "$REPO_DIR/.publish-$ARCH.XXXXXXXX")"
trap 'rm -rf -- "$stage"' EXIT

if [ -d "$ARCH_DIR" ]; then
    # An exchange replaces the whole directory. Preserve operator files
    # by rejecting mixed-use directories before taking ownership of it.
    shopt -s dotglob nullglob
    for item in "$ARCH_DIR"/*; do
        [ -f "$item" ] || die "unexpected entry in publication directory: $item"
        case "${item##*/}" in
            finnos.db|finnos.db.sig|finnos.files|finnos.files.sig) continue ;;
            finnos.db.tar.zst|finnos.db.tar.zst.sig|finnos.files.tar.zst|finnos.files.tar.zst.sig|*.pkg.tar.zst) ;;
            *.pkg.tar.zst.sig) [ -f "${item%.sig}" ] || die "orphaned signature: $item" ;;
            *) die "unexpected file in publication directory: $item" ;;
        esac
        [ ! -L "$item" ] || die "unexpected symlink in publication directory: $item"
    done
    shopt -u dotglob nullglob
    # Copy only release artifacts. repo-add regenerates the short links.
    for kind in db files; do
        old="$ARCH_DIR/finnos.$kind.tar.zst"
        verify "$old"
        cmp -s "$old" "$ARCH_DIR/finnos.$kind" &&
            cmp -s "$old.sig" "$ARCH_DIR/finnos.$kind.sig" ||
            die "short and long index names disagree for $kind"
        install -m 644 "$old" "$old.sig" "$stage/"
    done
    metadata="$(bsdtar -xOf "$stage/finnos.db.tar.zst" '*/desc')"
    while IFS= read -r filename; do
        [[ "$filename" == *.pkg.tar.zst && "$filename" != */* && -f "$ARCH_DIR/$filename" ]] ||
            die "missing or invalid indexed package: $filename"
    done < <(awk '/^%FILENAME%$/ {getline; print}' <<<"$metadata")
    for old in "$ARCH_DIR"/*.pkg.tar.zst; do
        [ -f "$old" ] || continue
        verify "$old"
        install -m 644 "$old" "$old.sig" "$stage/"
    done
fi

STAGED_PKGS=()
declare -A seen=()
for pkg in "${PKGS[@]}"; do
    base="${pkg##*/}"
    dest="$stage/$base"
    if [ -f "$dest" ]; then
        cmp -s "$pkg" "$dest" || die "package bytes changed for $base, bump pkgrel"
    else
        install -m 644 "$pkg" "$dest"
    fi
    meta="$(bsdtar -xOf "$dest" .PKGINFO)" || die "invalid package: $base"
    name="$(awk -F ' = ' '$1=="pkgname" {print $2}' <<<"$meta")"
    version="$(awk -F ' = ' '$1=="pkgver" {print $2}' <<<"$meta")"
    arch="$(awk -F ' = ' '$1=="arch" {print $2}' <<<"$meta")"
    [[ "$arch" == any || "$arch" == "$ARCH" ]] || die "wrong architecture for $base"
    [[ "$name" =~ ^[[:alnum:]@_+][[:alnum:]@_+.-]*$ && -n "$version" &&
        "$base" == "$name-$version-$arch.pkg.tar.zst" ]] || die "package metadata mismatch for $base"
    [ -z "${seen[$name]:-}" ] || die "duplicate input package: $name"
    seen[$name]=1
    if [ "$RESIGN" = 1 ] || [ ! -f "$dest.sig" ]; then
        gpg --batch --yes --no-armor --detach-sign --local-user "$fingerprint" --output "$dest.sig" "$dest"
    fi
    verify "$dest"
    chmod 644 "$dest.sig"
    STAGED_PKGS+=("$dest")
done

repo-add --verify --sign --key "$fingerprint" --include-sigs "$stage/finnos.db.tar.zst" "${STAGED_PKGS[@]}"
for kind in db files; do
    verify "$stage/finnos.$kind"
    chmod 644 "$stage/finnos.$kind.tar.zst" "$stage/finnos.$kind.tar.zst.sig"
    rm -f "$stage/finnos.$kind.tar.zst.old" "$stage/finnos.$kind.tar.zst.old.sig"
done
chmod 755 "$stage"
if [ -d "$ARCH_DIR" ]; then
    mv --exchange --no-copy -T "$stage" "$ARCH_DIR"
else
    mv --no-copy -T "$stage" "$ARCH_DIR"
fi

if [ -n "$RSYNC_DEST" ]; then
    echo "==> syncing $REPO_DIR/finnos/ -> $RSYNC_DEST"
    rsync -avz --delete-after --delay-updates -- "$REPO_DIR/finnos/" "$RSYNC_DEST"
fi

echo "==> published ${#STAGED_PKGS[@]} package(s) to $ARCH_DIR"
