# Apple Wi-Fi screenshots

> Historical PR captures and test notes predate the window header redesign.
> Settings now uses /usr/bin/nmcli directly. A PATH override will not replace
> it. Use a disposable network namespace for connection tests. Driver
> installation now uses pacman and requires explicit consent.


Taken in the running `finnos` libvirt VM with the real Settings app and a fake
Apple DMI/PCI tree in a private mount namespace. The VM locale is
`de_DE.UTF-8`, so the German catalogue is shown. See
[../apple-wifi-vm-test.md](../apple-wifi-vm-test.md) for the build and test
commands.

| File | What it shows |
|---|---|
| `01-network.png` | Full 1920×1080 frame: Network page with the Apple WLAN row, status, Network Details and the interface row. |
| `02-apple-wifi.png` | Full frame: Apple WLAN subpage with the missing-firmware install card. |
| `03-network-window.png` | 800×540 crop of `01`. |
| `04-apple-wifi-window.png` | 800×540 crop of `02`. |
| `05-apple-wifi-installed.png` | Full frame after the stub install: ready state and success message. |
| `06-apple-wifi-installed-window.png` | 800×540 crop of `05`. |
| `07-network-installed.png` | Full frame with the firmware present (stub firmware, fresh launch): the Apple row is gone. |
| `08-network-installed-window.png` | 800×540 crop of `07`. |
| `09-bcm4360.png` | Full frame: the late-2013 iMac case (fake BCM4360, `bcma` bound, no `broadcom-wl`), with the install card. |
| `10-bcm4360-window.png` | 800×540 crop of `09`: the three-line `broadcom-wl` message, the licence card, the password field and the **Install** button. |

The Apple row is shown only while setup is needed (`appleWifiNeedsSetup`):
missing firmware, no bound driver, or a chip that needs `broadcom-wl`. Once the
firmware is present the row disappears and the Network page is the normal
status/details view.

The install button was exercised with a test-only stub helper that writes a
synthetic `ucode5.fw`; the real Broadcom archive was not downloaded. The real
helper was restored and the synthetic firmware removed afterwards.

`09`/`10` use a fake iMac14,2 with a BCM4360 (`14e4:43a0`) and
`bcma-pci-bridge` bound, which is what a real late-2013 iMac reports. The page
shows `WLAN-Treiber: keiner` (no Wi-Fi driver, only the bus bridge), the long
status text in three lines, and the install card with the password field and the
**Install** button, with no clipping and no overlap. The chip needs Broadcom's proprietary `broadcom-wl`;
FinnOS does not ship it, but the page offers an opt-in install that installs it
through pacman after a licence step. The manual path is in
[../apple-wifi-broadcom-wl.md](../apple-wifi-broadcom-wl.md).
