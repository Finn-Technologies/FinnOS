# Testing Network Details

Use a disposable Linux VM with NetworkManager, a private D-Bus and a pair
of virtual Ethernet interfaces. Keep the management interface outside
the test namespace. Start NetworkManager in that namespace. Create a
manual profile on eth1 with a colon in its name to exercise terse output
escaping.

```sh
nmcli connection add type ethernet ifname eth1 con-name "Lab: 1" \
  ipv4.method manual ipv4.addresses 192.0.2.3/24 ipv4.gateway 192.0.2.1 ipv6.method disabled
nmcli connection up "Lab: 1"
finn-settings --page network
```

Check the active name, address and connection state. Open Network Details.
Check that the header owns Back and Refresh and the content has no second
title. Turn off autoconnect, apply DNS server 192.0.2.53 and search domain
example.test, set MTU to 1400 and change the address to 192.0.2.14/24.
Read the profile back after each change.

```sh
nmcli -g connection.autoconnect,ipv4.dns,ipv4.dns-search,802-3-ethernet.mtu,ipv4.addresses connection show "Lab: 1"
```

The expected lines are `no`, `192.0.2.53`, `example.test`, `1400` and
`192.0.2.14/24`. With manual DNS, disabling IPv4 must explain how to
change DNS without modifying the profile. Without nmcli, the main page
must distinguish missing NetworkManager from a disconnected interface.

The integration run used NetworkManager 1.58.1 on aarch64, an offscreen
Qt window and a test adapter for sudo inside the isolated namespace.
The controller applied the changes and nmcli verified them. Real password
prompts, hardware association and physical input remain unverified.
The [original captures](network-settings/) predate the header redesign.
