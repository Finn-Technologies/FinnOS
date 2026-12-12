# Network settings screenshots

> Historical PR captures and test notes predate the window header redesign.
> Settings now uses /usr/bin/nmcli directly. A PATH override will not replace
> it. Use a disposable network namespace for connection tests. Driver
> installation now uses pacman and requires explicit consent.


Taken in the running `finnos` libvirt VM with the real Settings app, a fake
`nmcli` and a fake Apple DMI/PCI tree in a private mount namespace. The
`01`–`15` captures use the German catalogue (`de_DE.UTF-8`); `16`–`18` use
English (`en_US.UTF-8`). See
[../network-settings-vm-test.md](../network-settings-vm-test.md) for the build
and test commands.

| File | What it shows |
|---|---|
| `01-network.png` | Full 1920×1080 frame: Network page with the Apple WLAN row, status, details entry and interface. |
| `02-network-window.png` | 800×540 crop of `01`. |
| `03-network-details.png` | Full frame: details top with autoconnect and IPv4 Automatic. |
| `04-network-details-window.png` | 800×540 crop of `03`. |
| `05-ipv6-dns.png` | Full frame: IPv6 addresses and DNS from DHCP. |
| `06-ipv6-dns-window.png` | 800×540 crop of `05`. |
| `07-hardware-mtu.png` | Full frame: driver, MAC, link speed and MTU. |
| `08-hardware-mtu-window.png` | 800×540 crop of `07`. |
| `09-wifi-other-network.png` | Full 1920×1080 frame: Wi-Fi page with the saved profile `Home-Profile` marked connected although its name differs from the SSID, and the **Other network** row. |
| `10-wifi-other-network-window.png` | 800×540 crop of `09`. |
| `11-join-enterprise.png` | Full frame: **Other network** with Enterprise security, user name and CA certificate. |
| `12-join-enterprise-window.png` | 800×540 crop of `11`. |
| `13-network-services.png` | Network page with the captive-portal card, VPN and Proxy rows; fake connectivity `portal`, fake VPN profiles `Office` and `Work`. |
| `14-vpn.png` | VPN page: a VPN and a connected WireGuard profile, with WireGuard import. |
| `15-proxy.png` | Proxy page in manual mode with HTTP, HTTPS and bypass fields. |
| `16-join-tls.png` | 800×900 window, English: **Other network** with the security types **Open network**, **Enhanced Open**, **WPA2/WPA3**, **WPA3**, **WPA2-Enterprise** and **WPA3-Enterprise**; WPA3-Enterprise → TLS shows method PEAP/TLS, user name, client certificate and private key, no password field. |
| `17-saved-networks.png` | 800×540 window, English: the **Saved networks** page (Wi-Fi → **Saved networks**) with twelve profiles; the list fills the window down to the bottom and scrolls on its own. Back returns to the Wi-Fi page. |
| `18-saved-network.png` | 800×900 window, English: saved network **Home-Profile** with status, **Connect automatically** off, **Priority** High, **Metered network** and **MAC address** Stable, plus **Forget**. |

The connected state in `09` comes from the fake `nmcli` active list, with a
profile name that differs from its SSID. The addresses, DNS and MTU come from
the fake state (`10.0.2.15/24`,
`2001:db8::42/64`, `fe80::42`, `1500`). The interface name, MAC and link state
come from the VM's virtio interface. The Apple row is visible because the fake
iMac has a BCM4311 with no `b43` firmware; it is hidden when there is nothing
to set up.
