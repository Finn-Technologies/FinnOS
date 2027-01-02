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
For a missing UTF-8 locale such as `en_GB.UTF-8`, the helper requires a
matching system definition and `localedef`. It generates a standalone
locale, checks `locale -a` and removes the new directory on rollback.
The shared locale archive is unchanged. Region is accepted for compatibility;
the explicit timezone and locale control the configuration. Hostname and
console changes are written for the next boot.

The helper creates a locked account, initializes the profile as that user,
writes system configuration, checks the wheel policy, retires the setup rules
and sets the password through `chpasswd` on stdin. The system completion
marker is published last. On a reported failure after account creation, the
helper restores previous files from hard links and runs `userdel -r` for the
new account. Inspect cleanup diagnostics before retrying. This rollback covers
ordinary errors; power loss or a killed helper can require manual recovery.

## Graphical handoff

When `finn-shell` is active as the bootstrap user, the helper starts a
transient `finn-oobe-handoff.service` and passes the records on a pipe. The
worker requires the system manager's default cgroup v2 service path. This
keeps it alive when the setup window, shell and original helper exit. With
the shell inactive, provisioning ends at the ordinary greeter sign-in.

After committing setup, the worker stops the bootstrap desktop, disables
linger for `finn` and ends that user's runtime. It submits the new credentials
once through the login socket. The login daemon owns PAM authentication,
the session marker and all unit overrides. If startup fails and the marker
is absent, the worker requests the greeter. The administrator and completion
records remain in place so the user can sign in again without redoing setup.

Keep the Rust helper opt-in. It requires a locked bootstrap account and a
new username, and does not transfer a package manager prefix.
The installed setup UI and its authorization rules remain unchanged.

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

For the graphical cases, run these before removing the override:

```sh
sudo python3 tests/check-rust-provision.py --graphical
sudo python3 tests/check-rust-provision.py --recover
```

Both launch the installed setup app and submit its record format directly
to the staged helper inside the bootstrap shell cgroup. They check that the
caller dies, all four desktop units run as the new UID, and the administrator
can launch and focus Calculator through MCP. The recovery case forces the
new shell's startup to fail, checks the greeter and retries through PAM.
Frames are saved under `/run/finn-qa`. These tests do not drive the wizard
controls or exercise sudo authorization from the UI.

## Installed wizard and sudo verification

Use a separate disposable ARM64 QEMU development guest with the original
services running, a signed-out `finn` primary account, `20-finn-dev`, and
the builds above. Keep an independent administrator SSH connection open.
Create `/run/finn-disposable-qa` only in this guest. The fixture temporarily
replaces the installed helper, disables the broad development sudo rule,
locks `finn`, and starts the installed wizard with a dedicated setup rule.
Its backup is under `/root/finn-wizard-qa`. Always restore before rebooting.

1. Run `sudo python3 tests/check-rust-wizard.py start`. The fixture checks
   that sudo refuses the helper before granting the setup rule.
2. Use the actual wizard controls. Choose English (UK), United States, US
   keyboard and Continue offline. Enter a full name, `finnqa` for the
   account and hostname, and a unique disposable password. Try a mismatched
   confirmation, verify the error and correct it. Complete appearance and
   accessibility, acknowledge the privacy choices and press Get started.
3. If provisioning fails, check that the wizard remains open and no
   completion marker exists. Correct the missing resource and retry. After
   automatic sign-in, run `sudo python3 tests/check-rust-wizard.py verify`.
   It checks sudo journal entries, revocation of the grant, service UIDs,
   locale and Calculator focus. Copy `/root/finn-wizard-qa/desktop.jpg` out
   before cleanup.
4. Run `sudo python3 tests/check-rust-wizard.py restore` even after a failed
   check. Remove `/run/finn-disposable-qa` after restoring the guest.
