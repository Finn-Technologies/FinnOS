# Testing Network settings in the FinnOS VM

The `finnos` libvirt VM is the build and visual machine. It has Qt 6, cmake,
ninja, gcc and the host share at `/mnt/hostshare`. The screenshots in
[`docs/network-settings/`](network-settings/) come from this VM with a fake
`nmcli` and a fake Apple DMI/PCI tree in a private mount namespace. The
installed app and the VM's real network are untouched.

## Build

On the host:

```sh
rsync -a --delete --exclude=.git --exclude=out --exclude=build \
  --exclude=apps/pica --exclude=docs/superpowers \
  "finn os/" ~/VMs/shared/finn-src/
```

In the VM:

```sh
cp -a /mnt/hostshare/finn-src/. /tmp/finn-src/
cmake -S /tmp/finn-src -B /tmp/finn-build-all -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/finn-build-all --target finn-settings -j4
```

The binary is `/tmp/finn-build-all/apps/settings/finn-settings`; the matching
libraries are in `/tmp/finn-build-all/src/ui`.

## Fake `nmcli`

`/mnt/hostshare/fake-nmcli` is a 15-line state file behind a shell script. It
answers the probes the page makes and applies `connection modify` to the state:

```sh
install -Dm755 /mnt/hostshare/fake-nmcli /tmp/fake-bin/nmcli
printf '%s\n' auto "" "" "" "" no \
  10.0.2.15/24 10.0.2.2 10.0.2.3 lan yes 1500 \
  2001:db8::42/64 fe80::42/64 fe80::1 > /tmp/fake-nmcli-state
```

| Line | Field |
|---|---|
| 1 | `ipv4.method` |
| 2–3 | configured address, gateway |
| 4–5 | configured DNS, search domains |
| 6 | `ipv4.ignore-auto-dns` |
| 7–10 | live address, gateway, DNS, search domain |
| 11 | `connection.autoconnect` |
| 12 | MTU |
| 13–15 | IPv6 global, link-local, gateway |

Every call is appended to `/tmp/fake-nmcli.log`, which is the evidence for the
apply tests.

## Fake Apple hardware

The Apple WLAN row only appears when setup is needed. To show it, bind the fake
DMI/PCI tree from [apple-wifi-vm-test.md](apple-wifi-vm-test.md) into the
launch namespace. Without it the Network page has no Apple row and looks like
the installed state.

## Run

```sh
sh /mnt/hostshare/launch-network-test.sh
```

The script mounts the fake sysfs paths in a private namespace, puts
`/tmp/fake-bin` first in `PATH`, and starts the app as `finn` on
`/run/finn/wayland-0`. It opens on **About this device**; click **Network** in
the sidebar.

Capture the VM display with:

```sh
virsh -c qemu:///session screenshot finnos /tmp/finnos.ppm
```

The screenshots are the full 1920 × 1080 frame and an 800 × 540 crop of the
Settings window at `+560+244`.

| File | State |
|---|---|
| `01`/`02` | Network page: Apple row, status, details entry, interface with IPv6 and MAC |
| `03`/`04` | Details top: autoconnect, IPv4 Automatic, current address and gateway |
| `05`/`06` | IPv6 global/link-local/gateway and DNS `From DHCP` |
| `07`/`08` | Hardware: driver, MAC, link speed, MTU |

## What was exercised

- IPv4 **Automatic → Disabled → Automatic** through the buttons and Apply.
  The fake log shows `ipv4.method disabled` and `ipv4.method auto`; the state
  file follows.
- **Connect automatically** off and on: `connection.autoconnect no` / `yes`.
- **MTU** Apply: `connection modify … 802-3-ethernet.mtu 1500` followed by
  `connection up`, and the page reports **Netzwerkeinstellungen angewendet.**
- DNS manual and IPv4 manual were exercised in the earlier pass; the fields
  and validation are unchanged.

## Limits

- `nmcli` is a fake. No real NetworkManager, DHCP lease, Wi-Fi association or
  hardware link was involved.
- The VM has one virtio Ethernet interface. Wi-Fi, VPN and IPv6 editing were
  not tested on hardware.
- The Apple install path uses a stub helper; the real Broadcom download and
  `b43-fwcutter` extraction were not run. See
  [apple-wifi-vm-test.md](apple-wifi-vm-test.md).
- The VM screen locks after idle. Restarting `finn-shell` clears the lock in
  this dev VM; that is not a supported user flow.
