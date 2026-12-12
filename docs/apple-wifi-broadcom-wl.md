# Broadcom BCM4360 on iMac

Settings → Network → Apple Wi-Fi identifies the BCM4360 (14e4:43a0).
FinnOS does not ship Broadcom's proprietary driver. Connect via Ethernet
or a supported USB adapter to download it. Review the license before
enabling the consent switch and choosing Install.

The equivalent terminal command is `sudo finn-apple-wifi install-wl --accept-license`.
The helper checks the PCI device, requests `extra/broadcom-wl-dkms` and the
kernel headers through pacman, then checks that the running kernel can find
the module. It stops if the package or matching module is unavailable.

While the install runs, the page shows a clock and the last lines of the helper
output, so a slow download does not look frozen. Before it starts, the page
warns when the network is down or `/var` has less than 1 GB free.

## Check first

```
sudo finn-apple-wifi install-wl --accept-license --dry-run
```

The dry run performs the checks and prints the pacman command. It installs
nothing.

## Kernel updates

The helper asks pacman for headers for every installed kernel, not only the
running one, so a later boot into another kernel still has the module. A kernel
update may require a restart. Restart after installation and check the Wi-Fi
page. Module availability alone does not establish connectivity.

## Remove it

```
sudo finn-apple-wifi remove-wl
```

The same transaction by hand is `sudo pacman -Rns broadcom-wl-dkms`. Restart
afterwards. Settings → Network → Apple Wi-Fi offers the same removal when `wl`
is in use. The helper does not write a separate driver blacklist or unload
active drivers.

Physical BCM4360 association and DKMS builds on an iMac remain unverified.
