# Network drivers and firmware

FinnOS does not ship a driver installer. The kernel, `linux-firmware` and the
vendor-split firmware packages cover the hardware the distribution targets;
NetworkManager configures it. This is on purpose: a second package manager for
drivers would duplicate pacman, break on kernel updates and hide which licence
a binary blob carries.

## What ships

- **Wired**: `e1000e`, `igc`, `r8169`, `atlantic`, `virtio_net` and the other
  in-tree PCI/USB Ethernet drivers, plus their firmware where needed.
- **Wi-Fi**: the in-tree mac80211 drivers — `iwlwifi`, `ath9k`, `ath10k`,
  `ath11k`, `ath12k`, `mt76`, `rtw88`, `rtw89`, `rtl8xxxu`, `brcmfmac`,
  `b43` and `brcmsmac`.
- **Firmware**: `linux-firmware` with the Arch vendor splits
  (`linux-firmware-intel`, `-amd`, `-mediatek`, `-realtek`, `-broadcom`, …).
  `linux-firmware-broadcom` is what the Apple Wi-Fi page checks for.
- **Configuration**: NetworkManager. Settings reads and writes it through
  `nmcli`; there is no parallel network daemon.

## The Apple/Broadcom case

iMacs use Broadcom cards. `b43` and `brcmsmac` are in the kernel and are
GPL-2.0. The `b43` firmware is proprietary and is not in the image; Settings →
Network → **Apple Wi-Fi** offers the download only when the card is present and
the firmware is missing, after an explicit licence notice. See
[apple-wifi-vm-test.md](apple-wifi-vm-test.md) and
[`docs/apple-wifi/`](apple-wifi/).

The late-2013 to 2015 iMacs (iMac14,x and iMac15,1) carry a BCM4360
(`14e4:43a0`). Neither `b43` nor `brcmsmac` supports it, so the Apple page
reports the card and says that only `broadcom-wl` can drive it. It offers an
opt-in install that installs `broadcom-wl-dkms` through pacman after a licence step,
because no in-kernel driver helps. The page names the newer cards too: the
BCM43602 (late 2015) runs on `brcmfmac` with the firmware in
`linux-firmware-broadcom`, so it needs no `wl`; the BCM4364 (2019) is a
`brcmfmac` part with Apple firmware from a newer `linux-firmware` and is
outside this helper.

`broadcom-wl` is **not** shipped. It is proprietary, builds through DKMS
against every kernel, conflicts with the in-tree drivers and cannot be
redistributed with an MIT system image. A user who needs it can install
`broadcom-wl-dkms` through pacman, but FinnOS will not make that choice for them.
The step-by-step path, including the licence step and removal, is in
[apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md).

## What is not added

- **Out-of-tree Realtek drivers** (`rtl88x2bu`, `rtl8821cu`, …): only needed
  for USB adapters whose in-tree driver is missing. Shipping every variant
  would mean carrying unmaintained code and per-kernel rebuilds. The supported
  path stays `rtw88`/`rtw89`/`rtl8xxxu`.
- **A per-driver downloader in Settings**: the Apple page is the one exception,
  because the firmware is tiny, licence-gated and tied to a known card. A
  generic driver store is a different product.
- **Firmware status for every device**: the Network Details page already shows
  the bound driver. Extending that to a full `dmesg` viewer is diagnostic work,
  not a settings row.

## Checking a machine

```sh
lspci -k                 # controller, kernel driver in use
nmcli device status      # state and connection per interface
nmcli device show wlan0  # addresses, DNS, driver
dmesg | grep -i firmware # missing-firmware lines
```

If a card has no driver bound, the Apple page says so; for other vendors the
answer is a kernel/firmware update, not a Settings toggle.
