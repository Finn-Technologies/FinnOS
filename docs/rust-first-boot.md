# Rust first-boot provisioning

`finn-tools-rs` builds an experimental `finn-oobe-apply`. Keep the installed
helper and its permissions unchanged. The Rust binary is for a normal installed
boot with a locked `finn` bootstrap account, no active login and no existing
primary user or completion marker. Use a separate administrator connection
for guest testing.

The root helper accepts up to 8192 bytes of UTF-8 `key=value` records on
standard input. Supply `username` and `password` exactly once. Choose a new
local username and a password of 8–512 bytes. Keep credentials off the command
line and out of logs. Unknown fields, duplicate keys and control characters
are rejected. `--help` is read-only.

Optional fields are `full_name`, `hostname`, `locale`, `region`, `timezone`,
`kb_layout`, `kb_variant`, `dark`, `avatar_color` and `screen_zoom_enabled`.
The locale must already be installed. Region is accepted for compatibility;
the explicit timezone and locale control the configuration. Hostname and
console changes are written for the next boot.

The helper creates a locked account, initializes the profile as that user,
writes system configuration, checks the wheel policy, retires the setup rules
and sets the password through `chpasswd` on stdin. The system completion
marker is published last. On a reported failure after account creation, the
helper restores previous files from hard links and runs `userdel -r` for the
new account. Inspect cleanup diagnostics before retrying. This rollback covers
ordinary errors; power loss or a killed helper can require manual recovery.

The next sign-in goes through the greeter and PAM. The Rust helper does not
reuse existing accounts, transfer a package manager prefix, generate locales
or schedule a graphical session handoff. These differences still need
resolution before switching the installed setup UI.

## Installed ARM64 test

Build in a disposable QEMU guest:

```sh
cargo build --locked --manifest-path rust/Cargo.toml -p finn-tools-rs \
  --bin finn-oobe-apply --bin finn-login-auth
```

Stage both binaries in a root-owned `/run/finn-qa` directory. Use the
runtime-only login service override described in
[Rust session services](rust-session-services.md). Start with a signed-out
guest previously provisioned as `finn`, with a password, no `finnqa` user
and the standard configuration files present. Mark the disposable guest
with `/run/finn-disposable-qa`. Run `sudo python3 tests/check-rust-provision.py`.

The test temporarily removes the two provisioning records and locks `finn`.
It checks invalid requests, makes the sudo policy directory read-only inside
a private mount namespace to force rollback, then provisions `finnqa` with a
random password. It checks sudo access, rejects a second setup attempt and
a wrong password, and reads `desktop_state` through MCP after PAM login.
The cleanup restores the guest files, unlocks `finn` and removes the test
account. Remove the runtime override and staged binaries after verification.
