# Broadcom BCM4360 on iMac

Settings → Network → Apple Wi-Fi identifies the BCM4360 (14e4:43a0).
FinnOS does not ship Broadcom's proprietary driver. Connect via Ethernet
or a supported USB adapter to download it. Review the license before
enabling the consent switch and choosing Install.

The equivalent terminal command is `sudo finn-apple-wifi install-wl --accept-license`.
The helper checks the PCI device, requests `extra/broadcom-wl-dkms` and the
kernel headers through pacman, then checks that the running kernel can find
the module. It stops if the package or matching module is unavailable.
A kernel update may require a restart. Restart after installation and check
the Wi-Fi page. Module availability alone does not establish connectivity.

To remove the package, review the transaction from
`sudo pacman -Rns broadcom-wl-dkms` and restart. The helper does not write
a separate driver blacklist or unload active drivers.

Physical BCM4360 association and DKMS builds on an iMac remain unverified.
