# Rust session services

Full native installation images select the Rust login authority and
session broker. The Qt shell and notification service remain in use.
Existing installations can opt in separately.

## Native installation images

`base/mkfinniso` builds the two release binaries from the staged sources
after installing and stripping the classic suite. The installed paths use
relative links so the same files resolve in the live tree, SquashFS and
on the installed disk. The original executables and their checksums live
beside the login helper in `.finn-services`. The image retains the existing
setup helper for bootstrap account reuse and Homebrew ownership transfer.
It calls the Rust authority's deferred `--login-user` handoff.

From a trusted, root-controlled matching checkout, use
`sudo python3 -I tools/finn-rust-services status` to check the selection.
After signing out, `sudo python3 -I tools/finn-rust-services rollback`
restores the original two executables. Roll back before upgrading the
runtime or installing a different suite. The separate `install` command
below also replaces the setup helper and requires completed provisioning.

For destructive acceptance on a fresh ARM64 QEMU disk, use an independent
root test console and a trusted checkout. Before completing the first-boot
wizard, create `/run/finn-disposable-qa` and run
`python3 -I tests/check-rust-image.py`. The test checks the running wizard,
submits a generated setup record through the bootstrap sudo rule, verifies
the handoff, exercises PAM login and the real keyboard lock field, checks
MCP access and broker logout, then rolls back and repeats login and logout.
It leaves the test account and a frame in `/root/finn-image-qa`. Discard
the test disk. The test does not navigate the wizard pages.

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
PAM username and the current NSS identity. The default invocation serves
the installed login socket. A custom `--socket` is for protocol tests;
it does not authorize desktop startup or power actions.

After authentication the daemon writes the four unit overrides and publishes
the login marker last. It clears old lock state, reloads systemd, starts the
user runtime and broker, and checks the user manager, runtime directory,
bus and broker socket before starting the shell and wallpaper. It verifies
each unit is active before acknowledging login. Failed startup stops the
units, removes login files and reloads systemd before reporting the failure.
Logout is available through the broker or the root-only `--logout` command.
The daemon verifies both the request file owner and the complete marker
contents before acting on a broker request.

The Rust service supports expired local passwords with the installed `pam_unix`
stack. After PAM requires a change, the greeter has ten minutes to send
`CHPASS` for that username and UID. The daemon authenticates the current
password again, checks that PAM still requires a change, then calls
`pam_chauthtok` with `PAM_CHANGE_EXPIRED_AUTHTOK`. A successful change
requires a fresh login.

### Installed unit conditions and provisioning

The installed systemd units can invoke the Rust binary at the existing
helper path. `--may-start-session` permits setup before completion or a
marked desktop afterwards. `--may-start-greeter` requires a completed,
installed system with no marked user and a normal boot. Both checks are
read-only and run under the unit account. An unreadable or malformed
login marker fails both checks.

`--login-user NAME` is a root provisioning command. It starts an enabled
local account with a password, without asking for that password. Never grant
this command to the greeter or an unprivileged user. It refuses to overwrite
a marked login. `--no-restart` publishes the overrides and marker and leaves
the reload and handoff to the caller. `--linger` preserves an existing linger
setting; otherwise the helper disables it. `--clear-lock-state` requests a
compositor unlock and `--logout` ends the marked session. Both require root.

### Release activation and rollback test

Use a signed-out disposable ARM64 QEMU guest with the standard systemd units,
no login or session overrides and no `finnqa` user. Mark it with
`/run/finn-disposable-qa`. From an independent administrator connection run:

```sh
cargo build --release --locked --manifest-path rust/Cargo.toml \
  -p finn-tools-rs -p finn-session-client \
  --bin finn-login-auth --bin finn-oobe-apply --bin finn-session-rs
sudo python3 tests/check-rust-activation.py
```

The test bind-mounts temporary root-owned copies over the three installed
executables. It uses the original unit files and checks the running daemon
and broker inodes. It exercises the setup helper's help command, unit
conditions, deferred and immediate provisioning, startup failure, PAM
password changes, desktop access and logout. The test removes the mounts,
verifies all original executable hashes and checks login and logout again.
Remove the guest marker afterwards. A reboot also drops the mounts.
Use the [wizard test](rust-first-boot.md) for graphical setup.

### Persistent deployment after setup

Use an already provisioned, signed-out system with the standard service
paths on one filesystem. Keep an independent administrator connection
open. Build the three release binaries above from a trusted checkout.
The installer checks the ELF architecture and records local checksums;
it cannot establish the provenance of the build. Protect the checkout
and release files from modification by other users.

```sh
sudo python3 -I tools/finn-rust-services install
sudo python3 -I tools/finn-rust-services status
```

The tool keeps hard links to the original executables in `.finn-services`
beside the login helper. It links the three installed paths through one
selector, then atomically switches that selector to the Rust release.
It restarts the login authority and greeter, checks the running executable
and requests the account list over the login socket. A failed activation
attempts to restore the previous services. The selection survives reboot.
`status` checks the stored hashes and links on disk.

Sign out and roll back **before** running another deployment, package
upgrade or install that replaces these files:

```sh
sudo python3 -I tools/finn-rust-services rollback
```

Rollback restores the original file inodes, starts the services and removes
the deployment directory. It also handles an interrupted switch or a damaged
Rust release. If a backup hash fails or a managed link has been replaced,
the tool refuses to overwrite the files. Inspect them from the administrator
connection before proceeding.

For the destructive cold-boot test, use a disposable ARM64 QEMU guest as
above. Run `sudo touch /run/finn-disposable-qa` on each boot and invoke
`sudo python3 tests/check-rust-coldboot.py PHASE` from the checkout:

1. `install` records the original hashes, installs the release and checks
   each selected file against the build.
2. Power off and start the guest. `rust` checks the new boot ID, PAM login,
   service ownership, refusal of rollback during use, Calculator focus via
   MCP, broker logout and restoration of the original hashes.
3. Power off and start again. `original` verifies the original services and
   repeats the desktop checks. Collect the frames and records from
   `/root/finn-coldboot-qa` and remove that test directory and the guest marker.

### Directory login

The optional Rust daemon uses the [school enrollment policy](directory-login.md)
and `FINN_DIRECTORY_ACCOUNTS` roster. Listing reads the pinned names and IDs
without consulting NSS. A malformed roster disables directory choices.
Local names, UIDs and primary groups take precedence. At sign-in, the daemon
checks the selected NSS entry in both directions, requires a private home
owned by the pinned UID and checks the shell. It repeats these checks after
the `finn-login-directory` PAM stack authenticates the user and approves
access. Directory password changes remain with the provider.

With `FINN_DIRECTORY_KCM=1`, cleanup targets only a newly observed, unique
numeric KCM cache for that principal and UID when the collection was empty
and PAM reported KCM. Failed login attempts trigger cleanup as the user.
After successful startup the session unit runs cleanup when it stops.
The cache selection rules have unit coverage. The LDAP test below does
not verify live Kerberos tickets or Active Directory.

For directory sessions only, the daemon writes `FINN_DIRECTORY_SESSION`
to the root-owned shell override. The updated Qt shell invokes the Rust
helper with `--unlock-directory` as the session user, sending the password
over stdin. The helper reads the pin from the override, checks the caller's
effective UID and GID and the login marker, rejects local collisions and
revalidates NSS, shell and home before and after the dedicated PAM check.
It returns only an exit status. The shell keeps the desktop locked if the
check fails or exceeds 15 seconds. Local users retain `unix_chkpwd`.
Install the updated shell alongside the Rust authority; the service
deployment tool does not update the shell.

Use a signed-out, disposable ARM64 QEMU guest with OpenLDAP, SSSD, `sssctl`,
OpenSSL, Python evdev, uinput, `build/src/shell/finn-shell` and the Rust
debug build of `finn-login-auth`. Start with the original installed binaries,
without a managed Rust deployment. The guest must have no
configured directory provider or existing SSSD cache. From a separate
administrator connection, create `/run/finn-disposable-qa` and run
`sudo python3 tests/check-rust-directory.py`. The test temporarily configures
NSS, the shipped PAM policy, an isolated SSSD domain and a loopback-only
LDAP server with certificate verification. It checks access denial, identity
mismatch, home permissions, failed shell startup, rollback, a real application
launch, broker logout, offline refusal and local login during the outage.
Temporary bind mounts select the candidate shell and helper. A virtual
keyboard drives the real password field; MCP checks desktop access before
locking, after failed attempts and after recovery.
It restores the installed authority and removes the test identities. Copy
`/run/finn-directory-qa.jpg` for review, then remove the frame and guest
marker. Use a fresh guest if interrupted during configuration.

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
