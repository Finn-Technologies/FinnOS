#!/bin/bash
# Start the FinnOS Lima VM, deploy the current tree, then watch for edits.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

"$ROOT/vm/lima-setup.sh"
exec "$ROOT/vm/dev-watch.sh"
