#!/bin/bash
# Verify the public key before the first signed keyring package is available.
# Use only the target's initialized GPG directory, including during pacstrap.
set -euo pipefail

case "${1:-}" in
    # https://github.com/omacom/omarchy/tree/quattro/default/pacman
    omarchy|aurora) fingerprint=40DFB630FF42BCFFB047046CF0134EE680CAC571 ;;
    # https://github.com/asahi-alarm/asahi-alarm-keyring/blob/main/asahi-alarm-trusted
    asahi) fingerprint=12CE6799A94A3F1B5DDFFE88F576553597FB8FEB ;;
    *) echo "Unknown Apple Silicon repository" >&2; exit 1 ;;
esac
directory="${2:?missing target keyring}"
key="$(dirname "$0")/keys/$fingerprint.asc"
[ -d "$directory" ] && [ -s "$key" ] || exit 1
# Fail on a missing, different or additional primary key.
actual=$(gpg --homedir "$directory" --batch --no-options --with-colons --show-keys "$key" |
    awk -F: '$1=="pub" { primary=1 } $1=="fpr" && primary { print $10; primary=0 }')
if [ "$actual" != "$fingerprint" ]; then
    echo "Unexpected signing key for $1" >&2
    exit 1
fi
pacman-key --gpgdir "$directory" --add "$key"
pacman-key --gpgdir "$directory" --lsign-key "$fingerprint"
