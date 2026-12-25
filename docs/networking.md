# Networking, Wi-Fi, Proxy & VPN

FinnOS manages all wired, wireless, and VPN connections through **NetworkManager** (`nmcli` / D-Bus via `src/system/desktop_services`) and exposes configuration in **Settings → Network** and three focused CLI helpers.

The native Settings preview reads link states and addresses with `ip -brief address show`. A link state cannot establish internet connectivity. Configuration opens full Settings through the user session broker.

---

## 1. Wi-Fi & Hidden / Enterprise Networks (`tools/finn-wifi-join`)

The visible network list creates private profiles for desktop users. On seatd,
`50-finn-network.rules` allows the session and shell services to scan, toggle
Wi-Fi, control connections and edit the user's own profiles. System-wide
profile changes still require separate authorization.

**Settings → Network** lists visible Wi-Fi networks, saved profiles (autoconnect, priority, metered status, random/stable MAC address), IPv4/IPv6/DNS/MTU details (keyed by connection UUID), and an **Other network** flow backed by `finn-wifi-join`.

`finn-wifi-join` supports open, Enhanced Open (`owe`), `wpa2-wpa3`, `wpa3` (SAE + required PMF), `wpa-eap` / `wpa2-eap` (PEAP/MSCHAPv2 or EAP-TLS), and `wpa3-eap` networks, including hidden SSIDs:

```sh
# Hidden WPA2/WPA3 personal network (prompts for password on stdin)
finn-wifi-join --ssid "OfficeNet" --security wpa2-wpa3 --hidden

# WPA3-Enterprise (EAP-TLS) dry run
finn-wifi-join --ssid "Corp" --security wpa3-eap --user alice \
    --eap tls --client-cert /path/cert.pem --client-key /path/key.pem --dry-run
```

Passwords are read from stdin and never echoed into argv or dry-run output.

---

## 2. System Proxy (`tools/finn-proxy`)

`finn-proxy` manages user-level proxy environment variables in `~/.config/environment.d/90-finn-proxy.conf`:

```sh
finn-proxy get
finn-proxy set --http http://proxy.local:8080 --https http://proxy.local:8080 --no-proxy localhost,127.0.0.1
finn-proxy clear
```

---

## 3. VPN & WireGuard (`tools/finn-vpn`)

`finn-vpn` wraps NetworkManager VPN and WireGuard profiles:

```sh
finn-vpn list
finn-vpn import /path/to/profile.conf   # WireGuard or OpenVPN profile
finn-vpn up <name>
finn-vpn down <name>
```

---

## 4. Network Drivers & Apple Broadcom Wi-Fi

- Standard wired and wireless adapters use in-kernel Linux drivers and `linux-firmware` packages listed in `base/packages.<arch>`.
- Cellular / WWAN (`ModemManager`, SIM/SMS) is **not implemented** in v1.
- For older Intel iMac Broadcom Wi-Fi cards (`b43` firmware or proprietary `broadcom-wl`), see [apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md) and [hardware.md](hardware.md).
