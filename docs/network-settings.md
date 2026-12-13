# Network settings

Settings → Network answers two questions without turning into a wall of
switches: **is the machine connected, and how do I change the address?**

The page is deliberately split in two surfaces:

- **Network** — the live state: connection type, IPv4 address, a sign-in
  banner for a captive portal, and the entries for VPN, Proxy and Network
  Details. No switches.
- **Network Details** — the settings people actually change: autoconnect,
  IPv4, IPv6, DNS, hardware (driver, MAC, cloned MAC, link speed, MTU), one
  row per interface with state, IPv4, IPv6, MAC and a Wi-Fi on/off switch,
  and the hostname.

Screenshots are in [`docs/network-settings/`](network-settings/); the VM recipe
is in [network-settings-vm-test.md](network-settings-vm-test.md).

The window header shows the current page title and a Back button on both
subpages. Refresh reads the active profile again. Settings reads the first
active Ethernet or Wi-Fi profile asynchronously using /usr/bin/nmcli.
Edits target its UUID and reactivation specifies its interface. Shared and
link-local IPv4 modes are outside the editor's scope. The editor stays
unavailable if the profile cannot be read or matched to the active device.

## What is visible

| Place | Value | Source |
|---|---|---|
| Status | Ethernet / Wi-Fi / Connected / Offline | NetworkManager + `QNetworkInterface` |
| IPv4 address | `10.0.2.15 (enp2s0)` plus the connection name | `nmcli` |
| Interface badge | `Connected`, `Link up`, `Connecting`, `No cable`, `Down` | interface flags and address state |
| Network Details | name, device, type | `nmcli connection show` |
| Interfaces (Details) | name and type, IPv4, first global IPv6, MAC, badge | `QNetworkInterface` |
| IPv4 | current address, netmask, gateway | `IP4.ADDRESS`, `IP4.GATEWAY` |
| IPv6 | global address, link-local, gateway | `IP6.ADDRESS`, `IP6.GATEWAY` |
| DNS | current servers and `From DHCP` / `Manual` | `IP4.DNS`, `ipv4.ignore-auto-dns` |
| Hardware | driver, MAC, link speed, MTU | sysfs (`/sys/class/net/<dev>/device/driver`, `speed`), `802-3-ethernet.mtu` / `802-11-wireless.mtu` |

The interface state is not guessed from the IP alone: a port with a cable but
no lease reads **Link up**, a disconnected port reads **No cable**, and a
Wi-Fi interface that is still associating reads **Connecting**. Loopback and
invalid interfaces are filtered out.

## Wi-Fi

Wi-Fi keeps its own sidebar item, as on macOS: one pane for the radio, the
scan list and the profiles, and **Network** for the connection state and the
IP settings. The two do not repeat each other's controls.

The Wi-Fi page shows the radio switch, the scanned networks, the saved
profiles and **Other network**. A saved profile row carries the autoconnect
switch and **Forget**; both ask for the administrator password only when sudo
needs one.

**Other network** opens a subpage for a network the scan list cannot show:

| Field | Values |
|---|---|
| Network name | SSID, required |
| Security | Open, Enhanced Open (OWE), WPA2/WPA3, WPA3, WPA2-Enterprise, WPA3-Enterprise |
| Hidden network | on / off |
| Password | required unless the network is open |
| User name | enterprise only |
| CA certificate | enterprise only; optional, the system store applies when empty |

The page runs `/usr/bin/finn-wifi-join` with root rights. Personal networks
get an explicit `wpa-psk` (WPA2/WPA3), `sae` (WPA3) or `owe` profile, so a
hidden SSID joins with the right key management; enterprise creates a
`wpa-eap` profile with PEAP/MSCHAPv2 and brings it up. The password
reaches the helper on stdin; it never appears in `argv`, so `/proc` does not
show it. The helper prints its `nmcli` calls with `--dry-run`, and
`tests/test_apple_wifi.py` checks the personal, enterprise and invalid cases.

Saved profiles are read in the background. One probe runs at a time and a
request that arrives during a run is folded into one follow-up, so a slow
NetworkManager cannot freeze the page. The connected profile is the one
NetworkManager reports as active in
`nmcli -t -f NAME,TYPE,AUTOCONNECT,ACTIVE connection show`, not the profile
whose name happens to match the SSID: a profile may be named "Home-Office"
while its SSID is "Home", and it still shows **Connected**.

Saved networks live on their own page, opened from Wi-Fi → **Saved
networks**. The list fills the window down to the bottom (four rows is the
floor) and scrolls when more profiles exist. Each row opens a profile page
with **Connect automatically**, **Priority**, **Metered network**, the
per-network **MAC address** mode and **Forget**. The list itself only reads;
every change runs from the profile page, and Back returns to the list.

## What is editable

| Setting | Values | Implementation |
|---|---|---|
| Connect automatically | on / off | `connection.autoconnect yes\|no` |
| Priority (saved profile) | Low / Normal / High | `connection.autoconnect-priority -10\|0\|10` |
| Metered (saved profile) | Automatic / Metered / Not metered | `connection.metered unknown\|yes\|no` |
| MAC address (saved profile) | Hardware / Random / Stable | `802-11-wireless.cloned-mac-address preserve\|random\|stable` |
| IPv4 | Automatic / Manual / Disabled | `ipv4.method auto\|manual\|disabled` |
| IPv4 manual | address, subnet mask, gateway | validated in the app, sent as `address/prefix` |
| DNS | Automatic / Manual | `ipv4.dns`, `ipv4.dns-search`, `ipv4.ignore-auto-dns` |
| MTU | 576–9000 | `802-3-ethernet.mtu` or `802-11-wireless.mtu` |
| Cloned MAC | empty (`preserve`), `random`, `stable` or a MAC address | `802-3-ethernet.cloned-mac-address` / `802-11-wireless.cloned-mac-address` |
| Hostname | 1–63 letters, digits, `-` | `hostnamectl set-hostname` |
| Wi-Fi interface | managed yes / no | `nmcli device set <dev> managed` |

DNS is independent of the IPv4 mode on purpose. **Automatic IPv4 + manual
DNS** is a common request (DHCP address, own resolver), and the two controls
must not fight each other. Manual DNS requires at least one valid DNS server.

IPv4, DNS and MTU apply run `nmcli connection modify …` followed by
`connection up`; autoconnect only runs the modify. The result is reported on
the page. The app does not edit files in `/etc` and does not talk to
`systemd-networkd`. If `sudo` needs a password, the page shows an
**Administrator password** field; the password goes to `sudo -S` on a pipe,
is held in memory only for the command chain, cleared afterwards, and never
written to a log or a file. Invalid addresses, masks, DNS servers and MTU
values are rejected before a command runs.

NetworkManager rejects manual IPv4 DNS when IPv4 is disabled. Apply Automatic DNS first. Settings never silently deletes manual DNS to disable IPv4.

## Network services

The Network page keeps the three services that own their own flow behind one
**Open** button each, so the live page stays short.

### VPN

`tools/finn-vpn` lists the NetworkManager profiles of type `vpn` and
`wireguard` and connects, disconnects or imports them. Import copies a
WireGuard `.conf` into `/etc/NetworkManager/system-connections` with mode 600
through `nmcli connection import type wireguard file …`, so the key never sits
in the home directory afterwards. The page shows one row per profile with its
type and state; **Connect** and **Disconnect** run `nmcli connection up|down`
through sudo and report the error text. Profiles are not parsed or rewritten
by Settings; NetworkManager keeps the secrets.

### Proxy

`tools/finn-proxy` writes `~/.config/environment.d/90-finn-proxy.conf` for the
current user. It sets `http_proxy`, `https_proxy`, `HTTP_PROXY`,
`HTTPS_PROXY` and, when given, `no_proxy`/`NO_PROXY`. No root and no
NetworkManager are involved. systemd user sessions read that directory at
login, so the page says **Applies to new sessions.**: a running app keeps the
old proxy until the next sign-in. **Off** removes the file. The URL must start
with `http://`, `https://` or `socks5://`; errors name the offending value
with any password masked.

### Captive portal

Settings runs `nmcli networking connectivity check` when the network state
changes and on Refresh, at most every 10 seconds. When it answers `portal`,
the Network page shows a **Sign in to the network** card and **Open login
page** opens the gateway in the browser, or `http://neverssl.com/` when no
gateway is known.

### Hostname and cloned MAC

The hostname field sits at the end of Network Details and validates 1–63
letters, digits and inner hyphens before it runs `hostnamectl set-hostname`
through sudo. The cloned MAC field is in the Hardware section: empty means
`preserve`, and `random`, `stable` or a full MAC address are accepted. It
writes the profile property and brings the connection up again, so the new
address is visible in the next probe.

### Per-interface Wi-Fi

Each Wi-Fi row in the interface list has a switch that runs
`nmcli device set <dev> managed yes|no`. Turning it off stops scan and
connect for that card only; Ethernet and the other cards keep working. The
switch is hidden for non-Wi-Fi interfaces.

### WPA-Enterprise with EAP-TLS

**Other network** offers the security types by their WPA names: Open,
Enhanced Open (OWE), WPA2/WPA3, WPA3, WPA2-Enterprise and WPA3-Enterprise.
WPA2/WPA3 uses `key-mgmt wpa-psk` with optional protected management frames;
WPA3 uses `sae` with `802-11-wireless-security.pmf 3`; Enhanced Open uses
`owe` and needs no password. WPA3-Enterprise is `wpa-eap` with PMF required.
The enterprise types offer PEAP (user name, password, optional CA) and TLS
(user name, client certificate, unencrypted private key, optional CA). The
page checks that both files exist before it calls the helper; TLS sends no
password. `tools/finn-wifi-join` adds `802-1x.eap tls`, `802-1x.client-cert`
and `802-1x.private-key` and still reads the PEAP password from stdin, never
from `argv`. 192-bit suite-B mode is not offered. A password-protected client
key is not supported: NetworkManager cannot ask for its passphrase at boot
without an agent.

## What is intentionally not here

The page is not a NetworkManager front end. These exist in macOS, Windows and
GNOME, but each one needs its own flow, privileges or password handling, and
putting them on this page would bury the common settings:

- Ethernet link on/off (only the Wi-Fi card can be unmanaged per interface);
- public/private network profile (only meaningful with a firewall integration);
- DNS over TLS (needs a resolver decision, not a checkbox);
- Wi-Fi scan and saved networks (the existing Wi-Fi flow already scans
  and connects);
- IPv6 configuration (SLAAC/DHCPv6/manual/disabled) — the current values are
  shown, editing is a separate pass;
- static routes and a per-connection proxy (the proxy is user-wide by design);
- encrypted EAP-TLS keys and 802.1X wired profiles.

They stay on the roadmap as separate surfaces rather than as extra rows here.
The main page fits on one 800 × 540 screen; the details page scrolls.

## How this compares

| | macOS | Windows 11 | GNOME | FinnOS |
|---|---|---|---|---|
| Live IPv4/IPv6/DNS | yes | yes | yes | yes |
| Edit IPv4 + DNS | yes | yes | yes | yes |
| IPv6 editing | yes | yes | yes | not yet |
| MTU, cloned MAC | hidden (advanced) | adapter advanced | Identity tab | Hardware section |
| Proxy / VPN | separate panes | separate pages | separate panels | separate pages in Settings |
| Shows driver and firmware | partly | advanced | no | yes |

The comparison is the reason for the split: macOS and Windows keep advanced
networking in separate panels, and GNOME keeps VPN and proxy out of the main
connection page. FinnOS does the same and adds the two facts that are hard to
find elsewhere — the bound driver and the missing firmware state.
