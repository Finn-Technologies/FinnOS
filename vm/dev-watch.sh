#!/bin/bash
# Poll the source tree and redeploy after edits, without extra host packages.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
INTERVAL="${FINN_WATCH_INTERVAL:-1}"
QUIET="${FINN_WATCH_QUIET:-1.5}"

snapshot() {
    find "$ROOT" \
        \( -name .git -o -name build -o -name .commandcode -o -name __pycache__ \) -prune -o \
        -type f -exec shasum {} + | shasum | awk '{print $1}'
}

echo 'Watching FinnOS sources. Press Ctrl-C to stop.'
previous="$(snapshot)"
while true; do
    sleep "$INTERVAL"
    current="$(snapshot)"
    [ "$current" = "$previous" ] && continue
    previous="$current"
    while true; do
        sleep "$QUIET"
        current="$(snapshot)"
        [ "$current" = "$previous" ] && break
        previous="$current"
    done
    echo
    echo '==> source change detected; deploying'
    if ! "$ROOT/vm/deploy.sh"; then
        echo 'Deploy failed; watching for the next change.' >&2
    fi
    previous="$(snapshot)"
done
