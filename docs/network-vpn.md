# VPN helper

`tools/finn-vpn` is the small root-side helper behind the Network → VPN page.
NetworkManager owns the profiles, so a VPN created by `nmcli` or another tool
appears in Settings without a second store. The helper is MIT, like the rest
of FinnOS's own code.

```sh
finn-vpn list
sudo finn-vpn up NAME
sudo finn-vpn down NAME
sudo finn-vpn import FILE
```

- `list` reads `nmcli -t -f NAME,TYPE,ACTIVE connection show` and prints only
  VPN profiles, one per line: `NAME<TAB>TYPE<TAB>yes|no`, sorted by name. Tabs
  keep the output readable when a profile name contains a colon.
- `up` and `down` activate and deactivate the profile by name.
- `import` adds a WireGuard `.conf` file. Other VPN types (OpenVPN, IPsec) are
  listed and can be started, but not created here; NetworkManager stores their
  secrets.

`--dry-run` validates the arguments and prints the `nmcli` command with shell
quoting, but changes nothing. It does not need nmcli or root. `NMCLI` overrides
the binary for tests.

The helper never writes a secret: VPN passwords and keys stay in the
NetworkManager profile, and no argument carries one.

Tests: `python3 -m unittest tests.test_finn_vpn`. They use a fake `nmcli` that
records its argv, so sorting, the colon-escaped name, import arguments and the
dry run are checked without a real VPN.

Limits: the helper does not edit `/etc/NetworkManager`, does not read profile
secrets, and does not create OpenVPN profiles.
