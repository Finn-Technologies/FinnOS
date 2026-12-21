#!/usr/bin/env bash
# Capture the real desktop output of this disposable FinnOS guest.
set -euo pipefail
name=${1:?screenshot name}
[[ $name =~ ^[a-zA-Z0-9._-]+$ ]]
dir="$HOME/finn-evidence"
mkdir -p "$dir"
out="$dir/$name.png"
if ! timeout 8s grim "$out" >/dev/null 2>&1 || [[ ! -s $out ]]; then
    rm -f -- "$out"
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    raw="$tmp/desktop.png"
    printf '%s\n' "$raw" >/run/finn/state/capture-request
    for _ in {1..50}; do
        [[ -s $raw && -f $raw.done ]] && break
        sleep 0.1
    done
    test -s "$raw"
    cp -- "$raw" "$out"
fi
test -s "$out"
python3 - "$out" <<'IMG'
import sys
with open(sys.argv[1], 'rb') as image:
    assert image.read(8) == b'\x89PNG\r\n\x1a\n'
IMG
printf 'CAPTURED %s\n' "$name"
