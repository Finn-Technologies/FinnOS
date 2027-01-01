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

Keep the installed `finn-login-auth` service in place. The experimental
Rust binary requires root and the greeter group. On Linux it checks socket
peer credentials, limits authentication to accounts offered by the greeter,
and responds `ERR session-start-failed` after successful PAM verification.
It cannot establish the user session, manage password changes or perform
logout. Never point it at a live login socket. For isolated tests use
`--socket` with a dedicated root-owned directory in a disposable guest.
Production promotion requires session startup and rollback, account policy,
PAM lifecycle, login, logout, suspend and authenticated unlock tests.
