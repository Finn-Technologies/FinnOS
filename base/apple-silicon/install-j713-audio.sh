#!/bin/bash
# Run only inside the J713 image. The repository's v1 package carries J700 tuning only.
set -euo pipefail
revision=2285f4a4ed1c79ec7755bdec553300640e7fd0a7
digest=db002130b3575c7f4df956219e7cef6fbc20eeb1c4a13e53ed7cccda907e36be
work=$(mktemp -d /var/tmp/finn-audio.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
cd "$work"
curl --fail --location --retry 3 "https://codeload.github.com/aurora-silicon/speakerguardd/tar.gz/$revision" -o source.tar.gz
echo "$digest  source.tar.gz" | sha256sum -c -
tar -xzf source.tar.gz --strip-components=1 --no-same-owner
chown -R nobody "$work"
runuser -u nobody -- env HOME="$work" CARGO_HOME="$work/.cargo" cargo build --locked --release \
    -p aurora-speaker-tuning -p sgv2-supervisor -p sgv2-lv2

install -Dm755 -t /usr/bin target/release/{speakerguardd,aurora-speaker-tuning}
install -Dm644 -t /usr/lib/lv2/sgv2.lv2 target/release/libsgv2_lv2.so crates/sgv2-lv2/lv2/sgv2.lv2/*.ttl
install -Dm755 -t /usr/libexec/speakerguardd packaging/session/speakerguardd-*
install -Dm644 -t /usr/libexec/speakerguardd packaging/session/{gen,wiring}.py
install -Dm644 -t /usr/share/speakerguardd packaging/session/{gate,parity}.json
install -Dm644 -t /usr/share/licenses/speakerguardd LICENSE crates/aurora-speaker-tuning/LICENSE-aurora-audio-dsp
for unit in packaging/systemd/*; do
    case "${unit##*/}" in
        speakerguardd-graph.service|speakerguardd-session.service) scope=user ;;
        *) scope=system ;;
    esac
    install -Dm644 -t "/usr/lib/systemd/$scope" "$unit"
done
# Provisioning and the silent self-check are dependencies of the supervisor.
systemctl mask speakersafetyd.service
systemctl enable speakerguardd.service speakerguardd-sleep.service speakerguardd-seat.path
systemctl --global enable speakerguardd-graph.service speakerguardd-session.service
