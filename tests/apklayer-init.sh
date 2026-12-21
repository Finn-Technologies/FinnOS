#!/bin/bash
set -eu
export PATH=/usr/local/bin:/usr/bin
mountpoint -q /proc || mount -t proc proc /proc
mountpoint -q /sys || mount -t sysfs sysfs /sys
mountpoint -q /dev || mount -t devtmpfs devtmpfs /dev
mkdir -p /dev/shm /dev/pts
mount -t tmpfs tmpfs /dev/shm
mount -t devpts devpts /dev/pts
mountpoint -q /run || mount -t tmpfs tmpfs /run
install -d -m700 -o finn /tmp/finn-runtime /run/finn /run/finn/state
modprobe vkms
ls -l /dev/dri
chgrp video /dev/dri/card*
chmod g+rw /dev/dri/card*
if runuser -u finn -- dbus-run-session -- bash /opt/apklayer-window.sh; then
  echo FINN_WINDOW_TEST_PASSED
else
  echo FINN_WINDOW_TEST_FAILED
fi
sync
poweroff -f
