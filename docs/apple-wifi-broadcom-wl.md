# Apple iMac Broadcom Wi-Fi (`broadcom-wl` & `b43`)

Older Intel iMacs equipped with Broadcom BCM4360 (`14e4:43a0`) or legacy `b43` cards need **proprietary** Broadcom drivers or firmware that FinnOS does not bundle in the ISO. FinnOS's own code remains MIT-licensed; installing these components is strictly opt-in and requires explicit license acceptance.

---

## 1. Opt-In Installation

Connect temporarily over Ethernet or a USB Wi-Fi adapter, then either open **Settings → Network → Apple Wi-Fi** (shown automatically when a supported card needs setup) or run `finn-apple-wifi` from Terminal:

### BCM4360 (`broadcom-wl` proprietary driver)
Preview what will be installed without changing the system:
```sh
sudo finn-apple-wifi install-wl --accept-license --dry-run
```

Install `broadcom-wl-dkms` and matching kernel headers for every installed kernel:
```sh
sudo finn-apple-wifi install-wl --accept-license
```
Reboot after installation so the kernel binds the new module cleanly without unloading active network devices mid-session.

### Legacy `b43` Cards (proprietary firmware)
Download the pinned `broadcom-wl-5.100.138.tar.bz2` archive (verified by SHA-256) and extract firmware with `b43-fwcutter`:
```sh
sudo finn-apple-wifi install-b43 --accept-license
```
For offline machines, pass `--archive /path/to/broadcom-wl-5.100.138.tar.bz2`.

---

## 2. Removal (Return to In-Kernel Drivers)

Remove the proprietary `broadcom-wl` driver through **Settings → Network → Apple Wi-Fi → Remove driver**, via the helper:
```sh
sudo finn-apple-wifi remove-wl
```
or directly with pacman:
```sh
sudo pacman -Rns broadcom-wl-dkms
```
Reboot afterward so the in-kernel driver stack takes over cleanly.
