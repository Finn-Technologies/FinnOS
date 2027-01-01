# Rust session client & broker daemon (`finn-session-rs`)

This crate provides:

- **`finn-session-client`** (library + CLI): synchronous client for the signed-in
  user's session broker. Public API (`CATALOGUE`, `INSTALLED`, `ICON_DIR`, `App`,
  `Entry`, `catalog`, `list`, `launch`, `power`) is unchanged from prior releases.
- **`finn-session-rs`** (daemon binary): drop-in Rust replacement for the C++
  `finn-session` launch broker during transition (named `finn-session-rs` so both
  binaries can coexist cleanly). Run it as the signed-in user; root is refused.
- **`finn-notifications-rs`** (optional `notifications` feature): receives
  session bus notifications for the Rust shell. See the [service checks and
  limitations](../../docs/rust-session-services.md).

## Running the client

From this crate, run `cargo run --bin finn-session-client -- catalog ../../assets/apps.registry`
to inspect the shipped catalogue offline. This shows IDs, names, and icon names
without claiming anything is installed.

Within a signed-in FinnOS session, use `list` for current installation state or
`launch <id> [arg]` to ask the broker to launch an installed app.

The `LOGOUT` wire request remains available even if the registry is unreadable.
The broker verifies the marker UID, then atomically publishes the exact login
record as the session user. `OK logging out` acknowledges the request; the root
login service independently checks its contents and owner and stops the units.

## Running the broker daemon

```sh
finn-session-rs [--socket PATH] [--registry PATH] [--installed PATH]
```

Defaults resolve from `FINN_SESSION_SOCK` (else `$XDG_RUNTIME_DIR/finn/session.sock`),
`FINN_REGISTRY` (else `/usr/share/finn/apps.registry`), and `FINN_INSTALLED`
(else `/var/lib/finn/installed`). A missing installed file reports zero installed
apps and never fabricates installed state.

Security & lifecycle guarantees:
- Binds the UNIX socket with mode `0600` (parent directory `0700`), refusing to
  clobber a live listener and cleaning up stale sockets on startup and exit.
- Verifies `SO_PEERCRED` peer UID strictly equals `geteuid()` on every connection
  before reading request bytes (no root authority, rejects other users).
- Speaks the line-oriented IPC protocol matching `src/session`: `PING`,
  `APP.LIST`, `APP.LAUNCH <id>[\t<arg>]`, `APP.OPEN <target>` for ordinary
  files, links and installed IDs, and `POWER.ACTION suspend|poweroff|reboot`.
- Spawns installed registry executables directly via `Command` + `setsid()` with
  zero shell invocation, and rejects malformed, NUL-bearing, CR-bearing,
  unterminated, or oversized (>64 KiB) frames.
- Handles `SIGTERM` and `SIGINT` cleanly and removes the socket file on exit.

## Current scope (transition notes)

The C++ `finn-session` remains the source of additional compatibility verbs not
yet ported to `finn-session-rs` (`COMPAT.STATUS`, `COMPAT.PROBE`, `WIN.RUN`,
`APP.UNINSTALL`, `LOGOUT`, and `.desktop`/Flatpak/AppImage/runtime discovery).
APK installation via `APP.OPEN` requires the full desktop broker.
