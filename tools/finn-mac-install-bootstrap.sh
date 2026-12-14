#!/bin/bash
# finn-mac-install-bootstrap.sh — Safe macOS Apple Silicon bootstrapper for finn-mac-install.
# Defaults to 100% read-only `--inspect` when invoked with no arguments.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALLER="${SCRIPT_DIR}/finn-mac-install"

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"

if [ "$OS_NAME" != "Darwin" ]; then
    echo "ERROR: finn-mac-install-bootstrap.sh must be run on macOS (detected: ${OS_NAME})." >&2
    exit 1
fi

if [ "$ARCH_NAME" != "arm64" ]; then
    if [ "$ARCH_NAME" = "x86_64" ] || [ "$ARCH_NAME" = "i386" ]; then
        echo "ERROR: Intel Mac (${ARCH_NAME}) detected." >&2
        echo "The Apple Silicon dual-boot installer is for arm64 Macs only." >&2
        echo "For Intel Macs, use the standard FinnOS USB/ISO installer (see docs/macbook-support.md)." >&2
    else
        echo "ERROR: Unsupported architecture '${ARCH_NAME}'. Apple Silicon (arm64) is required." >&2
    fi
    exit 1
fi

if ! command -v python3 >/dev/null 2>&1; then
    echo "ERROR: python3 is required (>= 3.9). Install Xcode Command Line Tools with: xcode-select --install" >&2
    exit 1
fi

if ! python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3, 9) else 1)'; then
    PY_VER="$(python3 -c 'import sys; print(".".join(map(str, sys.version_info[:3])))')"
    echo "ERROR: python3 >= 3.9 is required (found ${PY_VER})." >&2
    exit 1
fi

if [ ! -x "$INSTALLER" ]; then
    echo "ERROR: Could not find executable installer at ${INSTALLER}" >&2
    exit 1
fi

print_safe_workflow_banner() {
    cat <<'EOF'
FinnOS Apple Silicon Dual-Boot Bootstrapper (macOS arm64)
=========================================================
Recommended safe workflow (all preview commands below are 100% read-only):
  1. Inspect hardware & APFS headroom:
     tools/finn-mac-install-bootstrap.sh --inspect
  2. Plan partition layout (48 GiB default, >= 40 GiB macOS floor):
     tools/finn-mac-install-bootstrap.sh --plan --size-gb 48
  3. Collect Apple Wi-Fi/BT/multitouch firmware & Retina ICC profiles:
     tools/finn-mac-install-bootstrap.sh --collect-firmware ./finnos-stage
  4. Preview minimal macOS IPSW stub extraction (for Recovery OS / 1TR):
     tools/finn-mac-install-bootstrap.sh --prepare-stub ./finnos-stage --dry-run
  5. Preview FinnOS Apple Silicon release download & SHA-256 verification:
     tools/finn-mac-install-bootstrap.sh --fetch-release ./finnos-stage --dry-run
  6. Preview full uninstall & 100% macOS space reclaim steps:
     tools/finn-mac-install-bootstrap.sh --uninstall-plan

EOF
}

if [ "$#" -eq 0 ]; then
    print_safe_workflow_banner
    exec python3 "$INSTALLER" --inspect
elif [ "$1" = "-h" ] || [ "$1" = "--help" ]; then
    print_safe_workflow_banner
    exec python3 "$INSTALLER" --help
else
    exec python3 "$INSTALLER" "$@"
fi
