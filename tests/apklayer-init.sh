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
modprobe virtio_net
ip link set lo up
nic=$(ls /sys/class/net | grep -vx lo | head -1)
ip addr add 10.0.2.15/24 dev "$nic"
ip link set "$nic" up
ip route add default via 10.0.2.2
printf 'nameserver 10.0.2.3\n' > /etc/resolv.conf
curl --connect-timeout 15 --max-time 30 --silent --show-error -o /dev/null -w "GUEST_HTTPS %{http_code}\\n" https://f-droid.org/repo/entry.jar || true
modprobe vkms
ls -l /dev/dri
chgrp video /dev/dri/card*
chmod g+rw /dev/dri/card*
if runuser -u finn -- dbus-run-session -- bash /opt/apklayer-window.sh; then
  echo FINN_STORE_PROBES_COMPLETED
else
  echo FINN_WINDOW_TEST_FAILED
fi
sync
poweroff -f
