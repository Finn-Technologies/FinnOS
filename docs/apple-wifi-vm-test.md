# Testing Apple Wi-Fi in the FinnOS VM

> Historical PR captures and test notes predate the window header redesign.
> Settings now uses /usr/bin/nmcli directly. A PATH override will not replace
> it. Use a disposable network namespace for connection tests. Driver
> installation now uses pacman and requires explicit consent.


The `finnos` libvirt VM is the build and visual machine. It has Qt 6, cmake,
ninja, gcc, `b43-fwcutter`, and the host share at `/mnt/hostshare`. The second
VM, `finn-viewer-test`, is a separate test machine and is not used here.

The screenshots in [`docs/apple-wifi/`](apple-wifi/) were taken in this VM. No
physical iMac was available, so the real probe is exercised against a fake DMI
and PCI tree in a private mount namespace. The app has no test-only code path.

## Build

On the host, copy the tree into the shared folder (the VM sees it at
`/mnt/hostshare`):

```sh
rsync -a --delete --exclude=.git --exclude=out --exclude=build \
  --exclude=apps/pica --exclude=docs/superpowers \
  "finn os/" ~/VMs/shared/finn-src/
```

In the VM, build the app and the SDK it links against:

```sh
cp -a /mnt/hostshare/finn-src/. /tmp/finn-src/
cmake -S /tmp/finn-src -B /tmp/finn-build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/finn-build --target finn-settings -j4
```

The binary is `/tmp/finn-build/apps/settings/finn-settings`; the matching
libraries are in `/tmp/finn-build/src/ui`. Install the MIT helper and the
firmware extractor so the install card is complete:

```sh
pacman -S --needed --noconfirm b43-fwcutter
install -m755 /mnt/hostshare/finn-src/tools/finn-apple-wifi /usr/local/bin/
```

The helper refuses to download anything without `--accept-license`:

```sh
/usr/local/bin/finn-apple-wifi install-b43   # exits 2, prints the licence
```

## Fake the Apple card

The controller reads `/sys/class/dmi/id/{sys_vendor,product_name}` and scans
`/sys/bus/pci/devices` for vendor `0x14e4`, class `0x0280`. A private mount
namespace supplies those two paths only for this process:

```sh
mkdir -p /tmp/fake-sys/class/dmi/id \
         /tmp/fake-sys/bus/pci/devices/0000:00:1c.0 \
         /tmp/fake-sys/bus/pci/drivers/b43
printf 'Apple Inc.\n' > /tmp/fake-sys/class/dmi/id/sys_vendor
printf 'iMac12,1\n'   > /tmp/fake-sys/class/dmi/id/product_name
printf '0x14e4\n'     > /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/vendor
printf '0x028000\n'   > /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/class
printf '0x4315\n'     > /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/device
ln -s /tmp/fake-sys/bus/pci/drivers/b43 \
      /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/driver
```

`0x4315` is a BCM4311/BCM4312. The VM has no `/usr/lib/firmware/b43`, so the
page shows the missing-firmware status and the install card.

## The late-2013 iMac (BCM4360)

The late-2013 iMac (iMac14,2) has a BCM4360 (`14e4:43a0`). No in-kernel driver
supports it; a real machine binds `bcma-pci-bridge`, and only Broadcom's
proprietary `broadcom-wl` makes Wi-Fi work. Point the fake device at that bus
driver:

```sh
printf '0x43a0\n' > /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/device
mkdir -p /tmp/fake-sys/bus/pci/drivers/bcma-pci-bridge
ln -sfn /tmp/fake-sys/bus/pci/drivers/bcma-pci-bridge \
        /tmp/fake-sys/bus/pci/devices/0000:00:1c.0/driver
printf 'iMac14,2\n' > /tmp/fake-sys/class/dmi/id/product_name
```

The Network page then shows **Apple WLAN · BCM4360 · kein Treiber** with an
**Einrichten** button. The subpage shows the chip, `WLAN-Treiber: keiner` (only
the `bcma` bus bridge is bound), the message that names `broadcom-wl` and the
alternatives, and the install card with the wl text and an **Install** button.
Screenshots `09`/`10` show this state.

## Run

```sh
unshare -m --propagation private /bin/sh -c '
  mount --bind /tmp/fake-sys/class/dmi/id /sys/class/dmi/id
  mount --bind /tmp/fake-sys/bus/pci/devices /sys/bus/pci/devices
  exec runuser -u finn -- env \
    HOME=/home/finn \
    XDG_RUNTIME_DIR=/run/user/1000 \
    WAYLAND_DISPLAY=/run/finn/wayland-0 \
    QT_QPA_PLATFORM=wayland \
    XDG_SESSION_TYPE=wayland \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus \
    LD_LIBRARY_PATH=/tmp/finn-build/src/ui:/usr/local/lib \
    /tmp/finn-build/apps/settings/finn-settings --page network
'
```

The VM locale is `de_DE.UTF-8`, so the German catalogue is selected. The
Network page shows the **Apple WLAN** row only while setup is needed;
**Einrichten** opens the subpage. The same page has the separate **Network
Details** entry for IPv4, IPv6, DNS and hardware — see
[network-settings-vm-test.md](network-settings-vm-test.md).

Capture the VM display with:

```sh
virsh -c qemu:///session screenshot finnos /tmp/finnos.ppm
```

The screenshots in `docs/apple-wifi/` are the full 1920×1080 frame and an
800×540 crop of the Settings window: `01`/`03` Network with the Apple row,
`02`/`04` Apple WLAN, `05`/`06` after the install, `07`/`08` Network after
Back, where the row is gone because the firmware is present, and `09`/`10` the
BCM4360 page with the `broadcom-wl` message.

## Install action (stub)

The real helper downloads Broadcom's archive and checks its SHA-256. To test the
Settings button without that download, replace the helper with a stub that
writes a synthetic firmware file:

```sh
cat >/tmp/finn-apple-wifi-stub <<'EOF'
#!/bin/sh
mkdir -p /usr/lib/firmware/b43
printf 'synthetic test firmware\n' > /usr/lib/firmware/b43/ucode5.fw
exit 0
EOF
chmod +x /tmp/finn-apple-wifi-stub
mv /usr/local/bin/finn-apple-wifi /usr/local/bin/finn-apple-wifi-real
install -m755 /tmp/finn-apple-wifi-stub /usr/local/bin/finn-apple-wifi
```

Click **Installieren** on the page. The app's QProcess, success message, ready
state and **Zurück** button are exercised. The real download, checksum and
`b43-fwcutter` extraction are not run. Restore the helper afterwards:

```sh
rm -f /usr/local/bin/finn-apple-wifi
mv /usr/local/bin/finn-apple-wifi-real /usr/local/bin/finn-apple-wifi
rm -rf /usr/lib/firmware/b43
```
