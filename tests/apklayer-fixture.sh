#!/bin/bash
set -euo pipefail
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
mkdir -p "$RUNNER_TEMP/clients"
cd "$RUNNER_TEMP/clients"
verify() {
    local name="$1" sha="$2" signer="$3" f="$1.apk"
    curl --fail --location --retry 2 --proto '=https' --proto-redir '=https' "https://f-droid.org/repo/$f" -o "$f"
    echo "$sha  $f" | sha256sum -c -
    "$tools/apksigner" verify --print-certs "$f" > "$name.cert"
    grep -i 'SHA-256' "$name.cert" || cat "$name.cert"
    grep -i 'certificate SHA-256 digest:' "$name.cert" | grep -iF "$signer"
    "$tools/aapt" dump badging "$f" | sed -n '1p'
}
verify org.fdroid.fdroid_2000053 dac55a0d17b1edf7e7286b48cfbd70c7c52fbb32a00af062c68830a437c47959 43238d512c1e5eb2d6569f4a3afbf5523418b82e0a3ed1552770abb9a9c9ccab
verify com.aurora.store_78 83ead2873f1615e4ac87eafcba80dfb3f8c3969849f05faf1bcebeb9c1be2267 5c83c7672b929955dc0a1db89a5e6ae4389e2eae7ec939956041694e5815f532
verify org.localsend.localsend_app_663 9e392521bab55d38a893b506da66700a5712b874fea63182932ed0b8aa8ccf2d 3220c353a73cfbd0c2f3052471c445324cf452bcba26de1c473a52fe5c44e1d6
