#!/bin/bash
# Poll the source tree and redeploy after edits, without extra host packages.
set -euo pipefail
: "${FINN_HOST:?Start the Lima watcher with vm/dev.sh}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
INTERVAL="${FINN_WATCH_INTERVAL:-1}"
QUIET="${FINN_WATCH_QUIET:-1.5}"

snapshot() {
    find "$ROOT" \
        \( -name .git -o -name build -o -name .commandcode -o -name __pycache__ \
           -o -name .venv -o -name '*.dSYM' -o -name '*.iso' -o -name '*.o' -o -name '*.a' \) -prune -o \
        -type f -exec cksum {} + | cksum
}

deploy() {
    # Bash normally reads scripts incrementally. Source a complete copy in a
    # child shell so saving deploy.sh in place cannot shift its read position.
    if ! /bin/bash -c 'source "$0"' "$ROOT/vm/deploy.sh"; then
        echo 'Deploy failed; watching for the next change.' >&2
    fi
}

# Take each baseline before deploying so edits during a build stay pending.
previous="$(snapshot)"
deploy
echo 'Watching FinnOS sources. Press Ctrl-C to stop.'
while true; do
    sleep "$INTERVAL"
    # An editor can replace a file between find and cksum.
    current="$(snapshot)" || continue
    [ "$current" = "$previous" ] && continue
    while true; do
        sleep "$QUIET"
        next="$(snapshot)" || continue
        [ "$next" = "$current" ] && break
        current="$next"
    done
    [ "$current" = "$previous" ] && continue
    previous="$current"
    echo
    echo '==> source change detected; deploying'
    deploy
done
