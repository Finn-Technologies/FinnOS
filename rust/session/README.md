# Rust session client

From this crate, run `cargo run -- catalog ../../assets/apps.registry` to
inspect the shipped catalogue offline. This shows IDs, names and icon names.
It makes no claim about installation.

Within a signed-in FinnOS session, use `cargo run -- list` for current
installation state or `cargo run -- launch files` to ask the broker to open
Files. An optional single argument is forwarded verbatim, for example
`cargo run -- launch viewer "/home/me/Example file.pdf"`. The command
returns when the broker acknowledges the launch. Window creation can still
fail afterwards.

The client uses FINN_SESSION_SOCK when set or the session socket under an
absolute XDG_RUNTIME_DIR. It requires one of these and skips the legacy
temporary-directory fallback. The build reads shared paths from
`src/common/paths.hpp`. The client expects the current seven-field APP.LIST
format and rejects incomplete snapshots. Discovery, installation checks,
peer authorization and process creation remain in finn-session.
