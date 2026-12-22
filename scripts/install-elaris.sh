#!/usr/bin/env bash
set -euo pipefail

case $(uname -m) in
    aarch64) digest=91dd633b12fc541a88dbd7cd731b32e982db8e842e3d821a84d87f6990b41ad2 ;;
    x86_64) digest=59194de1230ea95bae71c006be29cee8dc123bfe28055865779d6ee046dd4ff9 ;;
    *) echo "Unsupported Elaris architecture" >&2; exit 1 ;;
esac
file=Elaris-0.1.0-linux-$(uname -m).tar.gz
prefix=${1:-/usr/local}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
archive=${ELARIS_ARCHIVE:-}
if [[ -z "$archive" ]]; then
    archive="$work/$file"
    curl -fLSs --retry 3 --proto '=https' -o "$archive" \
        "https://github.com/obliqueco/elaris/releases/download/v0.1.0/$file"
fi
printf '%s  %s\n' "$digest" "$archive" | sha256sum -c -
tar -xzf "$archive" --no-same-owner -C "$work"
test -x "$work/Elaris/bin/elaris"
test -x "$work/Elaris/libexec/ladybird-render"
install -d "$prefix/lib/elaris" "$prefix/bin"
cp -a "$work/Elaris/." "$prefix/lib/elaris/"
# Replace the old symlink atomically without writing through it into the browser.
launcher=$(mktemp "$prefix/bin/.elaris.XXXXXX")
trap 'rm -rf "$work"; rm -f "$launcher"' EXIT
cat > "$launcher" <<'LAUNCHER'
#!/bin/sh
export ELARIS_LINUX_TITLEBAR="${ELARIS_LINUX_TITLEBAR:-always}"
exec "$(dirname "$0")/../lib/elaris/bin/elaris" "$@"
LAUNCHER
chmod 755 "$launcher"
mv -fT "$launcher" "$prefix/bin/elaris"
