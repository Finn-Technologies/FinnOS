# Login and logout

FinnOS runs one interactive session at a time. The compositor stays root for
the display and input devices; signing in changes only the three session
services — `finn-session`, `finn-shell` and `finn-wallpaper` — to the account
that logged in. Signing out stops them and returns to the greeter.

There is no per-user compositor, no second seat, and no concurrent desktop.
Multiple local accounts can each own the machine in turn; they cannot own it at
the same time.

## The parts

| Program | Owns | Runs as |
|---|---|---|
| `finn-login-auth` (`tools/finn-login-auth.cpp`) | the login socket, PAM, the login marker, the session drop-in, the rate limiter, power verbs | `root` |
| `finn-greeter` (`apps/greeter/`) | the login and password-change screens | `greeter` |
| `finn-session`, `finn-shell`, `finn-wallpaper` | the desktop for the account that signed in | the logged-in account |
| `finn-accounts` | creating, editing and disabling accounts | `root` via `%wheel` |

The login record is two facts:

- `/run/finn/login-user` — two lines, `username` and `uid`, written only by
  `finn-login-auth` on a successful sign-in. It lives on tmpfs, so a reboot
  always returns to the greeter.
- `/etc/systemd/system/finn-session.service.d/10-login-user.conf` — the drop-in
  every session unit reads. It sets `User=`, `Group=`, `SupplementaryGroups=finn`,
  `WorkingDirectory=`, `HOME`, `USER`, `LOGNAME` and `XDG_RUNTIME_DIR`, and
  `Wants=`/`After=user-runtime-dir@<uid>.service`. The same generator is used by
  first-time setup, so there is one copy of that shape.

The unit `ExecCondition`s are the gate: `finn-login-auth --may-start-session`
allows the session only when the marker exists (or before OOBE has completed),
and `--may-start-greeter` allows the greeter only when setup is complete, the
machine is installed, no login is active, and the kernel command line is neither
the live medium nor recovery.

## The greeter

`finn-greeter` is an unprivileged account of its own:
`useradd -r -g greeter -G finn -d /var/lib/finn-greeter -s /usr/sbin/nologin`.
It has no home to keep and one supplementary group, `finn`, so it can reach the
compositor's Wayland socket. Its unit gives it a private runtime directory and
no persistent state; its `ExecCondition` keeps it off while OOBE has not run.
It is the `display-manager.service` alias but not a display manager in the
greetd sense: `finn-comp` already owns the seat.

The greeter is a client of `/run/finn/login.sock`, created by `finn-login-auth`
with mode `0660 root:greeter`. The service checks `SO_PEERCRED` on every
connection: the peer must be root or a process whose primary or supplementary
group is `greeter`. The greeter holds no other authority and never writes
`/etc/passwd`, PAM, systemd units or the login marker.

Its screen has five states, each driven by a fact from the controller:

| State | What it means |
|---|---|
| **Connecting** | the service has not answered, or the account list it sent cannot be used; the screen offers **Retry** and power, not a password field |
| **Accounts** | the service returned an account list; one account is selected and one password field is shown. A single account has a large portrait. With multiple accounts the ring marks the selected tile |
| **Changing** | the password was right and PAM demands a new one before the session may start |
| **Locked** | too many attempts; the screen shows the service's own countdown |
| **Starting** | the session-start plan is running; the form is not re-enabled because this process is about to be stopped |

The greeter cannot create, edit, disable or delete an account; cannot change a
password the service did not demand; cannot unlock a session; cannot choose a
different session type; cannot start a second session; and cannot do anything
to the machine except ask for the four verbs below. Every sentence it shows is
either a fact from the service or a catalogue string for the reply it sent; the
wire text is never rendered.

## The auth service

`finn-login-auth` is the only program in the tree with PAM authority. It binds
the socket in-process (not socket-activated) and only listens once the mode and
owner are set, so the path never accepts a connection before the service is
ready. One request is one connection: a header line, then the exact payload
bytes the header declares. A header is capped at 1024 bytes and a password
payload at 512 bytes; a request carrying more is refused rather than buffered
without bound.

Verbs:

| Verb | Request | Success |
|---|---|---|
| `LIST` | `LIST` | `OK count=<N>` and one row per account |
| `AUTH` | `AUTH <user> <bytes>` + password | `OK logged-in` |
| `CHPASS` | `CHPASS <user> <old-bytes> <new-bytes>` + both passwords | `OK password-changed` |
| `POWER` | `POWER reboot|poweroff|suspend` | `OK` |

The PAM stack (`/etc/pam.d/finn-login-auth`) is three `pam_unix` lines and
nothing else: `auth required`, `account required`, `password required`. There is
no `pam_systemd` session, no `nullok`, no `pam_exec` and no module between the
stack and the session environment; the compositor keeps the seat and the drop-in
carries the environment.

Before PAM, the service applies the shared account policy from
`src/system/accounts`: only human accounts (UID range, shell allowlist, home,
not `root`/`nobody`, bootstrap `finn` hidden when it is not the primary) are
candidates. A name that is not one of them shares one failure bucket with every
other unknown name. An account whose enabled state cannot be proved answers
`ERR account-status-unknown`; the greeter does not offer a
guess. `LIST` offers only enabled accounts with a known state and a password;
disabled, expired and passwordless accounts are not shown. An `AUTH` for one of
them answers `ERR auth-failed`, exactly like a wrong password — the login screen
is not an oracle for account state. An empty password is counted as a failure
before PAM runs.

The rate limiter is in memory: five failures lock a name for 30 seconds, each
further failure doubles the wait up to 300 seconds, and a success clears the
entry. A lock survives neither a service restart nor a reboot, and there is no
on-disk policy; this is a login screen, not an account-policy engine. Entries
older than an hour are pruned, so unknown names cannot grow the map forever.

### Password changes

Only the change PAM itself demanded is allowed. When `pam_acct_mgmt` returns
`PAM_NEW_AUTHTOK_REQD`, the service records that the account may change its
password for ten minutes and answers `ERR password-change-required`. The greeter
then shows the change screen and sends `CHPASS` with the old and new passwords.
The service checks that the pending change belongs to that name and has not
expired, re-authenticates with `pam_unix`, sets the old token where PAM accepts
it (otherwise the change prompts ask for the current password and the same pair
answers them), and runs `pam_chauthtok`; the prompts are answered by their text
(`New password`, `Retype new password`), never by position. The greeter then
signs in with the new password: a change that cannot log in is not reported as
success.

A voluntary password change on this socket is refused with
`ERR password-change-not-required`. Changing a password voluntarily belongs to
Settings → Users, where an administrator can reset it through the guarded
`finn-accounts` helper; letting the greeter do it would make the login screen a
password-setting authority for any account.

### Power

`POWER` accepts only `reboot`, `poweroff` and `suspend`, run as
`systemctl reboot|poweroff|suspend`. The service answers only after the command
returns; a refusal is shown, never swallowed. If the command cannot run, the
reply is `ERR unavailable` — the service is there, the action is not available —
which the greeter words separately from "the login service is not running."

## Reconcile, not lockout

The marker is a claim, so the service checks it against reality. At startup and
before every `AUTH`, it reads `/run/finn/login-user` and asks whether
`finn-session` is active or logind reports `State=active` for that name. A
marker with neither behind it is a crash or a stale file, not a login: the
marker and drop-ins are removed, the daemon is reloaded, the greeter is started,
and the next `AUTH` is allowed through instead of answering `ERR session-active`
forever. A marker with a live session is kept, and a second `AUTH` is refused
with `ERR session-active`.

The compositor's lock state is cleared on both boundaries. The session start
plan begins with `finn-login-auth --clear-lock-state` and the session stop plan
ends with it; either call removes `/run/finn/state/lock-request` and
`/run/finn/state/session-lock` and writes `/run/finn/state/unlock` until
`finn-comp` consumes it. A machine that signs in or out while the lock screen is
up therefore arrives at an unlocked desktop or an unlocked greeter, never a
desktop that swallows every click.

## Logout

Settings → Users → **Log out…** confirms once, then calls
`SettingsController::logOut()`. That is a client of `finn-session`, not of the
login socket:

1. `finn-session` receives `LOGOUT`, writes `/run/finn/state/logout-request`
   (the username and uid of its own session, created as that user, through a
   temporary file renamed into place) and replies `OK logging out`.
2. `finn-login-auth` watches the state directory, consumes the request, and
   accepts it only when the file's owner and body match the active marker.
3. The stop plan runs: stop `finn-shell` and `finn-wallpaper`, stop
   `finn-session`, `loginctl terminate-user <name>`, clear the lock state. Every
   app `finn-session` launched lives in its service cgroup, so stopping the
   broker ends all of them together.
4. The login files are removed, systemd is reloaded, the greeter starts, and the
   service logs `LOGOUT logged-out` only after the plan succeeds. A partially
   failed logout logs `failed` and does not claim success.

The interactive account holds no linger after first-time setup: the OOBE/console
handoff (`finn-login-auth --login-user`, which `finn-oobe-apply` calls) runs
`loginctl disable-linger <name>` for the new account, and nothing enables linger
for a greeter login, so an interactive account has none. The bootstrap `finn`
account keeps the linger setup gave it, which is why `/run/user/1000` can remain
after logging in as someone else — it is the provisioning account, not a second
session.

Settings does not close its own window after asking to log out. The login
service stops `finn-session` and everything under it; a window that vanished
first would look like a crash.

## Why not greetd

greetd is a fine small display manager, and it is not used here. FinnOS already
has a root compositor that owns the seat and a privileged helper that owns PAM;
adding greetd would mean a second greeter protocol, a second PAM conversation,
and a handoff of the seat between two display servers. The existing shape keeps
one compositor, one PAM stack and one login record, and the greeter is an
ordinary Wayland client like Settings. It also keeps the first-time setup path:
OOBE still hands the live session to the new account without going through a
display-manager login.

## Limits

- **One user at a time.** There is one seat, one session and one desktop.
- **No fast user switching.** Another account can sign in only after the current
  one logs out; there is no switch-user menu, no lock-screen account picker and
  no concurrent session.
- **No logout from the lock screen.** Logout is a Settings action; the lock
  screen only unlocks the current session and offers reboot/poweroff.
- **No network accounts.** Accounts and authentication are local. There is no
  directory service, SSO, Kerberos, LDAP or roaming home.
- **No password policy beyond a minimum length.** The login password change
  requires at least 8 bytes. There is no complexity rule, history, rotation or
  expiry UI; an expired password comes from PAM (`chage`) and is handled by the
  forced-change screen.
- **No PAM session.** The stack opens no session and does not run
  `pam_systemd`; the compositor keeps the seat, and the drop-in supplies the
  environment.
- **The limiter forgets.** Restarting `finn-login-auth` clears every lock and
  failure count.
- **No aarch64 build or run.** The login path was verified on x86_64 only; nothing was built or run on aarch64 for this stage.
- **Turkish is the only full catalogue.** Every greeter and logout string is in
  `src/ui/i18n/tr.json`; German ships a partial Settings catalogue (Apple Wi-Fi
  and the navigation labels), and other untranslated text falls back to English.
  The login flow is not fully translated into any other language.

## Troubleshooting

- **No greeter, but the machine boots.** Check
  `/usr/local/libexec/finn-login-auth --may-start-greeter; echo $?`. A non-zero
  exit means OOBE has not completed, the machine is not marked installed, a
  login is already active, or the kernel command line is the live/recovery one.
  Check `systemctl status finn-greeter finn-login-auth`.
- **No login, or the service answers unexpectedly.** Read
  `journalctl -u finn-login-auth`. Every attempt logs one line with the verb and
  the reply kind; a password is never logged. For the PAM prompt sequence, set
  `FINN_LOGIN_AUTH_DEBUG_PROMPTS=1` on the service (for example with
  `systemctl edit finn-login-auth`) and retry: the journal then names each
  prompt and whether it was answered as old, new or unanswered. Remove the
  override afterwards.
- **`ERR account-status-unknown`.** `/etc/shadow` or `/etc/group` is not
  readable, so the service cannot prove the account state. Check permissions and
  `finn-accounts list --status`.
- **`ERR session-active` with nobody at the desktop.** The marker is stale; the
  service reconciles it at startup and before AUTH. If it persists, read
  `/run/finn/login-user`, `systemctl status finn-session`, and
  `loginctl list-sessions`.
- **No audio after signing in.** PipeWire runs in the user manager:
  `systemctl status user@<uid>.service` and
  `systemctl --user status pipewire wireplumber` as that account.
- **The screen is locked after login or logout.** The plans clear the lock
  state; check that `finn-comp` is running and consumed
  `/run/finn/state/unlock`. The service logs a note when it does not.
