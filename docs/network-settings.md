# Network settings

Settings → Network answers two questions without turning into a wall of
switches: **is the machine connected, and how do I change the address?**

The page is deliberately split in two surfaces:

- **Network** — the live state: connection type, IPv4 address, the Network
  Details entry point and one row per interface with state, IPv6, MAC and type.
- **Network Details** — the settings people actually change: autoconnect,
  IPv4, DNS and hardware (driver, MAC, link speed, MTU).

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
| Interface row | name and type, IPv4, first global IPv6, MAC | `QNetworkInterface` |
| Interface badge | `Connected`, `Link up`, `Connecting`, `No cable`, `Down` | interface flags and address state |
| Network Details | name, device, type | `nmcli connection show` |
| IPv4 | current address, netmask, gateway | `IP4.ADDRESS`, `IP4.GATEWAY` |
| IPv6 | global address, link-local, gateway | `IP6.ADDRESS`, `IP6.GATEWAY` |
| DNS | current servers and `From DHCP` / `Manual` | `IP4.DNS`, `ipv4.ignore-auto-dns` |
| Hardware | driver, MAC, link speed, MTU | sysfs (`/sys/class/net/<dev>/device/driver`, `speed`), `802-3-ethernet.mtu` / `802-11-wireless.mtu` |

The interface state is not guessed from the IP alone: a port with a cable but
no lease reads **Link up**, a disconnected port reads **No cable**, and a
Wi-Fi interface that is still associating reads **Connecting**. Loopback and
invalid interfaces are filtered out.

## What is editable

| Setting | Values | Implementation |
|---|---|---|
| Connect automatically | on / off | `connection.autoconnect yes\|no` |
| IPv4 | Automatic / Manual / Disabled | `ipv4.method auto\|manual\|disabled` |
| IPv4 manual | address, subnet mask, gateway | validated in the app, sent as `address/prefix` |
| DNS | Automatic / Manual | `ipv4.dns`, `ipv4.dns-search`, `ipv4.ignore-auto-dns` |
| MTU | 576–9000 | `802-3-ethernet.mtu` or `802-11-wireless.mtu` |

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

## What is intentionally not here

The page is not a NetworkManager front end. These exist in macOS, Windows and
GNOME, but each one needs its own flow, privileges or password handling, and
putting them on this page would bury the common settings:

- interface up/down toggle (link control belongs to NetworkManager and has a
  real risk of cutting the connection you are editing);
- public/private network profile (only meaningful with a firewall integration);
- DNS over TLS (needs a resolver decision, not a checkbox);
- Wi-Fi scan and saved networks (the existing Wi-Fi flow already scans
  and connects);
- IPv6 configuration (SLAAC/DHCPv6/manual/disabled) — the current values are
  shown, editing is a separate pass;
- static routes, MAC clone/randomisation, hostname, proxy, VPN import.

They stay on the roadmap as separate surfaces rather than as extra rows here.
The main page fits on one 800 × 540 screen; the details page scrolls.

## How this compares

| | macOS | Windows 11 | GNOME | FinnOS |
|---|---|---|---|---|
| Live IPv4/IPv6/DNS | yes | yes | yes | yes |
| Edit IPv4 + DNS | yes | yes | yes | yes |
| IPv6 editing | yes | yes | yes | not yet |
| MTU | hidden (advanced) | adapter advanced | Identity tab | Hardware section |
| Proxy / VPN | separate panes | separate pages | separate panels | separate apps/pages |
| Shows driver and firmware | partly | advanced | no | yes |

The comparison is the reason for the split: macOS and Windows keep advanced
networking in separate panels, and GNOME keeps VPN and proxy out of the main
connection page. FinnOS does the same and adds the two facts that are hard to
find elsewhere — the bound driver and the missing firmware state.
