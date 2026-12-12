# Proxy

Settings → Network → **Proxy** stores a proxy for new desktop sessions. It
does not use root, NetworkManager or a running daemon.

The values live in `~/.config/environment.d/90-finn-proxy.conf`
(`$XDG_CONFIG_HOME` is respected, `FINN_PROXY_DIR` overrides the directory).
systemd user sessions read that directory at login and pass the variables to
every app they start afterwards:

```sh
http_proxy=http://proxy.lan:3128
https_proxy=http://proxy.lan:3128
HTTP_PROXY=http://proxy.lan:3128
HTTPS_PROXY=http://proxy.lan:3128
no_proxy=localhost,.lan,10.0.0.0/8
NO_PROXY=localhost,.lan,10.0.0.0/8
```

`no_proxy` and `NO_PROXY` only appear when the list is not empty.

## Commands

```sh
finn-proxy get
finn-proxy set --http http://proxy.lan:3128 --no-proxy localhost,.lan
finn-proxy clear
finn-proxy set --http http://proxy.lan:3128 --dry-run
```

`get` prints `mode=manual|none`, then `http=`, `https=` and `no_proxy=`.
`set` requires `--http`; `--https` falls back to `--http`. A URL must start
with `http://`, `https://` or `socks5://`. `clear` removes the file; a missing
file is not an error. `--dry-run` prints the target path and the file content
and changes nothing.

The file is written atomically with mode 0600, and a missing directory is
created with mode 0700. The helper masks `user:password@` in error messages.

## What it does not do

- A running session keeps the old proxy until the user signs in again.
- Only applications that read the proxy environment variables follow it.
  Browsers usually do; some toolkits ignore `no_proxy`.
- It is not a NetworkManager per-connection proxy and not a system-wide
  policy for services that start outside a user session.
- A proxy with credentials stores them in the 0600 file, because there is no
  secret service in the session.

Tests: `python3 -m unittest tests.test_finn_proxy`.
