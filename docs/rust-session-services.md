# Rust session services

These are opt-in Linux components. The installed desktop still uses the
production broker, Qt notification service and login authority.

## Notifications and application launch

Build with GTK 3 and GIO development files. The notification binary is
optional so ordinary session clients can build without GIO.

```sh
cargo build --locked --manifest-path rust/Cargo.toml \
  -p finn-session-client -p finn-shell-rs --features finn-session-client/notifications
cargo test --locked --manifest-path rust/Cargo.toml \
  -p finn-session-client --features notifications
xvfb-run -a -s '-screen 0 1280x832x24' \
  python3 tests/check-rust-session.py rust/target/debug
```

The last check needs Xvfb, xauth, Pillow, ImageMagick, dbus-run-session,
gdbus and notify-send. It starts the Rust desktop on a fresh bus, checks a
broker catalogue reply, captures the toast region and verifies replacement,
explicit close, expiry, shutdown and refusal of a second notification owner.

For a Rust desktop session, run `finn-notifications-rs` as the signed-in user
on the shell's session bus. It exits if `org.freedesktop.Notifications` is
already owned. It advertises plain body text, keeps at most 64 notifications
and publishes the newest first via atomic replacement of a private `0600`
file under `$XDG_RUNTIME_DIR/finn`. Both directories must be private and
owned by the user. Sender paths and markup rendering are unsupported.
Default expiry is five seconds; timeout zero persists until closed or evicted.
The shell's click dismissal is local. It does not send a D-Bus close signal.

The service checks the session lock marker before publishing and every
100 ms. It hides the snapshot while locked and restores unexpired entries
on unlock. The compositor must still conceal the desktop immediately:
the shell polls its snapshot asynchronously. Abnormal process termination
can leave a snapshot until restart or removal of the runtime directory.

`finn-session-rs` refuses root, preserves unrelated files and live sockets,
and removes its own socket on clean exit. Its standard location is under
the signed-in user's private runtime directory.

## Login boundary

The experimental Rust login service requires root and the greeter group.
It checks Linux socket credentials, local account policy, the authenticated
PAM username and the current NSS identity. Only the default invocation may
start a session. A custom `--socket` is for protocol tests; it does not
authorize desktop startup or power actions.

After authentication the daemon writes the four unit overrides and publishes
the login marker last. It clears old lock state, reloads systemd, starts the
user runtime and broker, and checks the user manager, runtime directory,
bus and broker socket before starting the shell and wallpaper. It verifies
each unit is active before acknowledging login. Failed startup stops the
units, removes login files and reloads systemd before reporting the failure.
Logout is available through the broker or the root-only `--logout` command.
The daemon verifies both the request file owner and the complete marker
contents before acting on a broker request.

Keep the installed helper for unit conditions and first-boot provisioning.
The Rust service supports expired local passwords with the installed `pam_unix`
stack. After PAM requires a change, the greeter has ten minutes to send
`CHPASS` for that username and UID. The daemon authenticates the current
password again, checks that PAM still requires a change, then calls
`pam_chauthtok` with `PAM_CHANGE_EXPIRED_AUTHTOK`. A successful change
requires a fresh login. Directory accounts and the full provisioning CLI
remain unsupported. Keep the production default in place.

### Disposable guest integration test

Build `finn-login-auth` from `finn-tools-rs` and `finn-session-rs` from
`finn-session-client` with `cargo build --locked --manifest-path rust/Cargo.toml`.
In a disposable ARM64 QEMU guest, stage the login binary at
`/run/finn-qa/finn-login-auth`. Use a runtime-only `ExecStart` override
for `finn-login-auth.service`, preserving the installed helper on disk.
Create a dedicated `finnqa` user with the comment `FinnOS disposable QA`,
a home directory, Bash and membership in the `finn` group. Mark the guest
with `/run/finn-disposable-qa`. Start at the greeter, then run
`sudo python3 tests/check-rust-login.py` from a separate administrator session.
The test resets only this temporary account's password, checks forced
expiry, administrative reset, replacement and replay rejection, forces a shell
startup failure, checks cleanup, tests login and both logout paths, and
leaves the desktop signed out. Repeat with a runtime-only override for the
Rust broker. Remove the test overrides and account after testing.
