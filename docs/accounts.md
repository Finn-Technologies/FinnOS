# Local accounts

FinnOS manages local human accounts on one machine. There is one interactive
session at a time: accounts sign in at the greeter (see
[login.md](login.md)), and the lock screen can unlock only the account that owns
the running session. Settings → Users creates and edits the accounts and can
log the current one out; it does not sign anyone in. See
[Current limits](#current-limits) for what that rules out.

Accounts are ordinary Linux accounts in `/etc/passwd`, `/etc/group` and
`/etc/shadow`. Apart from the shared policy in `src/system/accounts.{hpp,cpp}`,
there is no separate account database.

## What counts as a human account

The page and the helper apply the same filter (`list_accounts`):

- the UID is inside `/etc/login.defs` `UID_MIN`–`UID_MAX`, clamped to
  `1000`–`2999`; a host file can narrow the range but never widen it;
- the login shell's executable name is `bash`, `zsh` or `sh`, so
  `/usr/bin/zsh` counts as well as `/bin/zsh`;
- the home directory is set and is not `/`;
- the name is not `root` or `nobody`;
- the bootstrap `finn` account is shown only while it is the current session
  user or `/var/lib/finn/primary_user` names it; otherwise it is a machine
  identity, not a person. An empty `primary_user` hides it from every other
  login.

Every UID in `/etc/passwd` is reserved before this filter runs, so a service
account that is not shown can never have its UID handed to a new person.

| UID | Meaning |
|---|---|
| `0`–`999` | Service and system accounts. Never shown, never editable. |
| `1000`–`1999` | Human local accounts. `create` and `import` allocate the first free UID here and refuse when the range is full rather than borrowing another. |
| `2000`–`2999` | Reserved managed range. An account that already exists there is shown, but nothing is created in it yet. |
| `3000` and above | Outside the policy; not shown. |

A new account gets:

- a home directory under `/home/<username>` with `useradd -m`;
- `/bin/bash` as its shell;
- the supplementary groups `input`, `video`, `render`, `seat`, `finn` and
  `audio` (`finn` is the desktop access group: the display socket is
  `root:finn 0660`);
- for an administrator, `wheel` as well;
- `.config/finn/oobe_complete` and its avatar colour in
  `.config/finn/settings`, so the account is not sent through first-time setup
  if it ever starts a session.

Changing a role replaces the supplementary group list with that standard set.
Groups added by hand to an account are not preserved in this stage.

## Administrator and standard accounts

An administrator is a member of `wheel` or `sudo`. `wheel` is what grants
`sudo` through `/etc/sudoers.d/10-wheel` (`%wheel ALL=(ALL:ALL) ALL`, `0440`).
Settings labels the two roles **Admin** and **Standard**; an account with its
own rule in `/etc/sudoers` or `/etc/sudoers.d` is shown as **Admin (custom
rule)**.

The helper never rewrites an existing sudoers file. When no `10-wheel` exists
and an administrator is created or promoted, it writes the canonical rule with
mode `0440`; when a `10-wheel` exists but differs, it leaves it alone and warns
on stderr instead of silently widening or narrowing access. Role changes are
refused for an account with a direct sudoers rule; remove the rule first.

Guards that apply to `set-role`, `set-enabled` and `delete`:

- the account running the command cannot demote, disable or delete itself;
- the primary account (`/var/lib/finn/primary_user`) cannot be demoted,
  disabled or deleted;
- the last enabled administrator cannot be demoted, disabled or deleted;
- an account with an active session cannot be deleted without `--force`; the
  row shows **Active session**.

Password resets have a narrower guard: any administrator may reset an ordinary
account's password, including their own, but only a login running as the
primary account may reset the primary account's password from another session.
The primary account is the break-glass identity.

Mutating verbs require root. When they run through `sudo`, the invoking
`SUDO_USER` must be an enabled administrator in the same account list; direct
root is accepted for provisioning and tests. If `/etc/group` cannot be read,
the helper cannot prove who is an administrator and refuses to change anything
(exit code `78`) instead of trusting an empty list.

Disabling an account locks its password (`usermod -L`) and sets its expiry to
the epoch (`chage -E 0`); enabling reverses both. Disabling blocks new
authentication. It does not end a session that is already running — this stage
has no session termination.

## The Users page

Settings → Users lists the human accounts, primary and current first, then
administrators, then everyone alphabetically by display name. Each row shows
the display name, `@username`, home directory and role, with **You**,
**Disabled** and **Active session** badges where they apply.

Enabled state comes from `/etc/shadow`, which only root can read. Without
administrator access the page says account status is hidden and asks for the
administrator password to unlock it; it does not guess.

**Add user** offers two modes:

- **Single** — full name, username, an optional password, **Administrator**, and
  an avatar colour. An empty password field generates one.
- **Many** — one account per line as `Full Name, username[, admin|standard]`.
  The role defaults to **standard** when the third field is omitted; commas or
  tabs separate the fields, and blank lines are ignored. The page previews
  every row and names the ones with an error before anything is created. An
  empty password for a row generates one.

Bulk creation validates the whole batch before it starts. If a later row fails
while the import runs, the helper removes exactly the accounts that import had
already created, including a home directory the import created. An account or
home directory that existed before the import is left untouched.

Passwords generated by the helper are 20 characters from
`abcdefghjkmnpqrstuvwxyz23456789` — no `i`, `l`, `o`, `0` or `1` to confuse
when read aloud or copied by hand. They appear in the results table after the
batch, which offers **Copy CSV** and **Save CSV**. The table stays available
until you choose **Hide** or start a new batch; leaving the page does not
discard it.

Other actions:

- **Make standard / Make admin** asks for confirmation and applies the guards
  above.
- **Disable / Enable** asks for confirmation; the row then carries the
  **Disabled** badge.
- **Password** resets the account password, with **Require change at next
  login** (`chage -d 0`) when wanted.
- **Remove** deletes the account. **Also delete the home folder** is off by
  default: the account can no longer sign in, but its files stay.

A non-administrator sees the account list and the current user's profile, but
not the role, enable/disable or remove controls, and not **Add user**.

## The `finn-accounts` helper

`/usr/local/libexec/finn-accounts` is the only path through which Settings
changes `/etc/passwd`. It is installed by `make install` from
`tools/finn-accounts.cpp`; Settings runs it through `sudo`, asking for the
administrator password when `sudo -n true` does not already succeed.

```text
finn-accounts list [--status]
finn-accounts create --full-name NAME --username USER --password-file PATH \
                     --role admin|standard --avatar-color COLOR [--dry-run]
finn-accounts import --file PATH [--dry-run]
finn-accounts set-role --username USER --role admin|standard
finn-accounts set-enabled --username USER --enabled true|false
finn-accounts passwd --username USER --password-file PATH [--must-change]
finn-accounts delete --username USER [--remove-home] [--force]
```

`list` may run unprivileged; `list --status` reports enabled state only when run
as root and otherwise reports `enabledKnown=false` for every account. Every
mutating verb needs root and an enabled administrator as the sudo caller.
`--dry-run` on `create` and `import` prints the command it would run and changes
nothing, including sudoers.

The verbs that print TSV use a header line. `list` emits `username`,
`displayName`, `uid`, `homeDir`, `isCurrent`, `isPrimary`, `isAdmin`,
`customSudo`, `enabled`, `enabledKnown`, `activeSession` and `isManaged`;
`create` and `import` emit `username`, `password`, `ok` and `error` rows. The
other verbs print no TSV on success and explain a failure on stderr. Exit codes
are `0` success, `1` validation or runtime failure, `2` usage error, `77`
permission denied and `78` unsafe state (for example an unreadable group file).

Every command is an argv vector handed to `execvp`; there is no shell, so `;`,
`$(...)` or a newline in a full name or username is an argument, never syntax.
Passwords are never an argument, an environment variable, or a file the helper
keeps:

- Settings writes the secret to a `0600` file with a random name under the
  runtime directory (falling back to the system temporary directory) and passes
  its path in `--password-file`;
- the helper reads the first line, unlinks the file immediately, and pipes the
  password to `chpasswd` on stdin;
- for `create` and `import`, an empty password file means "generate one", which
  is how the page asks for a generated password; `passwd` does not generate one
  and refuses an empty password;
- a password containing control characters is refused, because `chpasswd`
  reads lines.

The settings page never passes the administrator's sudo password to the helper;
`sudo` consumes it on stdin.

## Current limits

These are real gaps, not missing documentation:

- **One session, no fast switching.** `finn-session`, `finn-shell` and the
  wallpaper service run as the account that signed in, set by the login
  drop-in. A second account signs in only after the current one logs out; there
  is no concurrent desktop, switch-user menu, or account picker on the lock
  screen. Settings → Users → Log out returns to the greeter.
- **No network accounts.** Accounts are local to the machine: no directory
  service, SSO, Kerberos, LDAP, roaming home directories, or account sync
  between machines.
- **No account password policy.** The helper only rejects empty and
  control-character passwords and generates a strong default when asked. There
  is no minimum length, complexity rule, rotation, or expiry UI here; **Require
  change at next login** is the only expiry control. The login screen's forced
  change does require at least 8 bytes (see [login.md](login.md)).
- **No self-service password change from Settings.** Every mutating verb,
  including `passwd`, needs an enabled administrator as the sudo caller, so a
  standard account cannot change its own password from this page; only `list`
  and the read-only `--dry-run` shapes run unprivileged. Self-service belongs to
  the Stage 2 login work.
- **No groups or classes UI.** Roles map to `wheel` and the standard desktop
  groups. There is no per-group policy, class, or shared-folder management.
- **No audit log, home encryption, or quota.** Account changes are neither
  recorded in a dedicated log nor constrained by a home-directory quota.
- **The managed UID range is reserved, not implemented.** Nothing creates or
  synchronises accounts in `2000`–`2999` yet.

A LAN account hub is Stage 3 and a real directory is later still;
[roadmap.md](roadmap.md) tracks them. One-machine login is Stage 2 and is
covered in [login.md](login.md).

## Translation

Every string the Users page adds uses `qsTranslate("FinnOS", ...)`, and every
account-flow toast or error in `apps/settings/settings_controller.cpp` uses
`QCoreApplication::translate("FinnOS", ...)`; all of those keys have an entry in
`src/ui/i18n/tr.json`. Turkish is the only catalogue shipped in the tree. Every
other locale falls back to the English source string, so the account flow is
fully translated in Turkish and only partly translated elsewhere; this stage
does not add other language catalogues. Row content (names, usernames, paths)
and helper error text passed through from `finn-accounts` are not translated.

## Where the facts live

| Fact | Source |
|---|---|
| Account model, filter, policy, guards | `src/system/accounts.{hpp,cpp}` |
| Root helper and its verbs | `tools/finn-accounts.cpp` |
| Settings controller calls | `apps/settings/settings_controller.cpp` |
| Users page | `apps/settings/ui/AccountsPage.qml` |
| `wheel` sudo rule | `/etc/sudoers.d/10-wheel` (`0440`) |
| Primary account | `/var/lib/finn/primary_user` |
| Tests | `tests/unit/test_accounts.cpp`, `tests/test_accounts.py`, `tests/test_accounts_page.py`, `tests/test_lock_screen.py` |
