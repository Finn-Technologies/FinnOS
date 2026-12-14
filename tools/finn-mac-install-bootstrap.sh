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

if [ "$#" -eq 0 ]; then
    exec python3 "$INSTALLER" --inspect
else
    exec python3 "$INSTALLER" "$@"
fi
