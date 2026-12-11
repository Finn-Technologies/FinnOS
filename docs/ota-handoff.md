# FinnOS OTA handoff — make updates actually install

> **Historical document.** Written 2026-11-30 against HEAD `22b952b`, before the
> Stage 1 account work. It records an OTA investigation and is not current
> product documentation. In particular, Settings account edits now go through
> `/usr/local/libexec/finn-accounts`, which writes the canonical
> `/etc/sudoers.d/10-wheel` rule (`%wheel ALL=(ALL:ALL) ALL`) when an
> administrator is created; the `createUser` / `changeUserPassword` /
> `deleteUser` names below no longer exist. See `docs/accounts.md` and
> `docs/security.md` for current behaviour.

Written for another agent. Read this whole file before touching code.

Goal: **a Dell OptiPlex installed with FinnOS must be able to update to a new
release, and stay updated.** Today it cannot. Below is what was tried, what
was actually verified, what is still broken, and what has to be built.

Repository: `/Users/abhi/Desktop/FinnOS`, branch `main`, HEAD `22b952b`.
Read `AGENTS.md`, `NAMING.md`, `docs/ota.md`, `docs/install.md` first — they
are the rules, not background. Two of them matter constantly here:
"never fake a capability" and "one copy of a fact".

---

## 1. State of the world

| Thing | State |
|---|---|
| Dell OptiPlex | installed **0.0.1A**, x86_64, A/B layout (`FINNOS_A`/`FINNOS_B`/`FINNOS_DATA`), GRUB |
| GitHub release | `v0.0.1B` **re-published twice**, latest asset 2026-11-30, `min_version=0.0.1A` |
| Channel pointer | `ota-stable` → `latest-x86_64.json`, signature verifies with `ota/finnos-ota-pubkey.pem` (`key_id=f2afa7131b369fe0`) |
| Dell has installed | **nothing.** It is still on 0.0.1A. Do not assume 0.0.1B ever landed. |
| CI | green on `22b952b` |
| Local dev VM (lima) | FinnOS aarch64, but **single-slot** (`layout: single`) — it cannot exercise a real A/B apply |

A published 0.0.1B payload was verified by hand: version file `0.0.1B`, ships
`finn_ota/bootmenu.py`, the fixed `grub-ab.cfg`, and the fixed `finn-settings`.
So the *payload* is right. The delivery is not.

---

## 2. The blocking bug (the one to fix first)

The Dell cannot run `sudo` **from the desktop at all**. The user saw:

```
sudo: The "no new privileges" flag is set, which prevents sudo from running as root.
```

### Why

`base/finn-session.service` has `NoNewPrivileges=yes` (line 23).
`finn-session` launches every desktop app through `posix_spawnp`
(`src/session/main.cpp:309`). The `PR_SET_NO_NEW_PRIVS` flag is **inherited by
children and cannot be cleared**, so every process under the session carries it.

Verified on the live VM:

```
finn-session   pid=484  NoNewPrivs=1     <-- the culprit
finn-shell     pid=485  NoNewPrivs=0
finn-comp      pid=449  NoNewPrivs=1
```

Consequence: **Terminal, Settings, every app** start with `NoNewPrivs=1`.
`sudo` refuses to work with it set, for any user, with or without a password.

This silently breaks THREE things:

1. My terminal instruction (`sudo finn-update --json apply`) — the user's error.
2. The Settings "Install" fix in `9bc9934` — it shells out to `sudo`, so it
   would fail the same way even with a correct password.
3. `apps/settings` user management (`createUser`, `changeUserPassword`,
   `deleteUser`) — all route through `sudo -n` / `sudo -S`.

*(Historical: these now run through `/usr/local/libexec/finn-accounts` via
`sudo`; creating an administrator writes the canonical `10-wheel` rule. See
`docs/accounts.md`.)*

### The fix to make

Pick ONE and do it properly; there are two legitimate designs.

**Option A — remove NNP from the launcher (simplest, weakest hardening).**
- Drop `NoNewPrivileges=yes` from `base/finn-session.service` **and**
  `base/airootfs/etc/systemd/system/finn-session.service` (they must stay
  identical — `base/mkfinniso --check` enforces it).
- Keep `finn-comp` NNP=yes if you like; it is not an ancestor of apps.
  **But verify that**, because if `finn-comp` starts apps too, it inherits.
- Note in the unit why it is omitted, in the same style `finn-shell.service`
  already uses at line 23 ("NoNewPrivileges is omitted so su/unix_chkpwd can
  verify passwords on lock"). Do not delete the reasoning.

**Option B — keep NNP and add a privileged helper (better, more work).**
- Keep `NoNewPrivileges=yes` on `finn-session`.
- Add a narrow root helper (D-Bus or a socket under `/run/finn`, or `pkexec`),
  e.g. `/usr/local/libexec/finn-ota-apply`, that runs **only**
  `finn-update apply` / `commit` / `rollback`, gated by a polkit action or a
  scoped `sudoers.d` entry exactly like `tools/finn-oobe-apply` already does.
- Point Settings' `applyUpdate()` at the helper instead of `sudo`.

Whichever you choose: **do not leave the terminal telling the user to run a
command that cannot work.** If you pick B, the docs and the Settings page must
say what the user should actually do.

### Also decide about the shell user

`finn-shell` runs as `finn` (uid 1000) while the desktop user is `abhi`
(`settings_controller.cpp:116` reads `$USER`). Two identities share a session.
That is likely why the original author chose `sudo -S` with a password. Make
the model explicit: either the desktop user is the session owner, or it is not.
Do not leave it ambiguous.

---

## 3. Everything already fixed on `main` (do not regress these)

These are in `22b952b` and verified; keep their tests passing.

### `9bc9934` — Settings installs as root, slots hidden
- `SettingsController::applyUpdate(const QString& adminPassword)` now goes
  through `sudo` (`-n` when passwordless, `-S` with the admin password
  otherwise) and reports the `finn-update` JSON `error` rather than an empty
  stderr line. Before, it ran unprivileged and apply's write to
  `/dev/disk/by-partlabel/FINNOS_<inactive>` was `EACCES` → "Update failed
  (exit 1)".
  **Still blocked by §2.**
- `SettingsApp.qml` has the admin-password row for the update page.
- GRUB slot entries gated behind `finn_show_slots`.

### `e2dfdbe` — the menu follows the armed slot
- New `src/ota/finn_ota/bootmenu.py`: `MENU_CFG` is the single source of the
  GRUB menu, plus `install_menu()` (installs it, disables `10_linux`,
  regenerates `grub.cfg`) and `seed_slot_boot_files()`.
- `ota/grub-ab.cfg` is **generated from** `MENU_CFG` — a test asserts the two
  are byte-identical. Regenerate it, never hand-edit one side:
  ```sh
  python3 -c "import sys;sys.path.insert(0,'src/ota');from finn_ota.bootmenu import MENU_CFG;open('ota/grub-ab.cfg','w').write(MENU_CFG)"
  ```
- `GrubBootBackend` calls `install_menu()` on apply and commit, and seeds
  `/boot/finnos/{a,b}/{vmlinuz,initramfs.img}` from the running slot.
- **Two GRUB bugs were found by actually booting built EFI images in QEMU** —
  both were invisible in source review:
  1. `load_env <path>` loads nothing when `$root` is `hd0` (no parentheses), so
     every slot variable was empty and the menu always booted slot A. Now bare
     `load_env`.
  2. `($root)/grub/grubenv` is not a safe path form; do not reintroduce one.
- Verified in QEMU: normal boot → entry `FinnOS Linux`, resolves slot `a`;
  armed to B → resolves slot `b`; slot entries appear only while armed.

### `22b952b` — refreshing the menu cannot fail an applied update
- `install_menu()` returns False instead of raising when it is not root, when
  `/etc/grub.d` is absent, or on `OSError`. A CI runner has `/etc/grub.d` but
  is not the installed machine; that raised out of apply after the slot was
  already written. Covered by a test.

---

## 4. What is still unverified or broken (be honest about these)

1. **§2 is unfixed.** Nothing on the Dell can escalate. Start here.
2. **No update has ever completed on real hardware.** Everything was verified
   in QEMU with built GRUB images, in the lima VM (single-slot), or by
   inspecting the artifact. The Dell has never booted slot B.
3. **The Dell's `/boot/grub/grub.cfg` is from install time.** `install_menu()`
   fixes this — but only once an apply runs, which §2 blocks. Chicken and egg.
   Consider shipping a one-time fix in a release that the user installs *by
   hand from a USB ISO* if the terminal path stays blocked.
4. **Stay-updated was never implemented.** `finn-update-check.timer` runs
   `finn-update check` — it only *reports*. Nothing applies or notifies. There
   is no "update available" surfacing to the desktop. See §6.
5. **Secret `FINN_OTA_SIGNING_KEY` is a CI secret**; there is no documented
   rotation path beyond `docs/ota.md`.
6. **`min_version` stepping** is untested against real releases (only unit
   tests).

---

## 5. How to verify anything here

Do not claim a change works without doing one of these.

```sh
# host Python suite (needs no display)
make test          # 106 tests, 4 skipped; must stay green
make test-unit     # C++20 under ASan/UBSan

# lint (generated token header, no app ids in src/comp, branding)
make lint && bash tools/check-branding.sh
```

**Booting GRUB for real** (this is how the two menu bugs were caught):
```sh
# 1. build modules + menu into an EFI image (arm64 modules exist in Arch)
grub-mkimage -O arm64-efi -o esp/EFI/BOOT/BOOTAA64.EFI -p /grub \
  -d /usr/lib/grub/arm64-efi normal echo search loadenv test regexp cat ls \
  part_gpt part_msdos fat ext2
#    NOTE: `loadenv` MUST be in the module list, or load_env silently does
#    nothing and you will "prove" a bug that is not there.

# 2. neutralise kernel loading so the menu only prints its decision
#    replace the `linux ...` line with `echo BOOTED slot=$finnos_slot_letter`

# 3. make a FAT ESP and boot it (host has qemu + edk2 firmware)
mkfs.fat -C -F 32 -n FINNOS_EFI esp.img 65536
mmd -i esp.img ::/EFI ::/EFI/BOOT ::/grub ::/finnos ::/finnos/a ::/finnos/b
mcopy -o -i esp.img esp/EFI/BOOT/BOOTAA64.EFI ::/EFI/BOOT/BOOTAA64.EFI
mcopy -o -i esp.img menu.cfg ::/grub/grub.cfg          # set timeout=1
mcopy -o -i esp.img grubenv ::/grub/grubenv
timeout 60 qemu-system-aarch64 -M virt -cpu cortex-a72 -m 512 -nographic \
  -bios /opt/homebrew/share/qemu/edk2-aarch64-code.fd \
  -drive file=esp.img,format=raw,if=none,id=d0 \
  -device virtio-blk-pci,drive=d0 -serial mon:stdio
```
Set the armed case with `grub-editenv <dir>/grubenv set finn_active_slot=a
finn_pending_slot=b finn_tries_left=2 finn_show_slots=1`.

**End-to-end A/B on Linux** (loopback images, real ext4, real grubenv):
```sh
sudo ota/verify-ab-linux.sh
```

**Dev VM**: `vm/deploy.sh` builds+installs+restarts. It is single-slot, so it
verifies the shell and the updater's read paths, **not** an apply.

Do not leave a lima VM dirty: macOS keeps stale Mach-O objects in the tree and
`make test-unit` will fail with "cannot execute binary file". Clean them or
build in a fresh copy.

---

## 6. Objective: "make updates go good"

Beyond unblocking §2, these are the things that make updates actually good
rather than merely possible. Each needs tests.

1. **A user can install an update without a terminal.** Settings → Software
   Update → Install, with a password prompt (or the helper from Option B), and
   a clear result. Failure must show the real reason, never a bare exit code.
2. **The machine stays updated.** Today nothing applies. Decide and implement:
   - surfacing "FinnOS X is available" in the shell/notification area, or
   - an opt-in `auto_download`/`auto_apply` path that arms a slot and asks for
     a reboot, or
   - at minimum, a notification and a non-zero exit the shell can show.
   `OtaConfig` already has `auto_check`/`auto_download`; wire them or delete
   them (do not leave dead settings — "never fake a capability").
3. **Rollback is trustworthy.** `finn-boot-health.service` commits only if
   `finn-comp` + `finn-session` + `/run/finn/wayland-0` +
   `/usr/share/finn/version` are all good, within 3 tries. Exercise the
   *failure* path on hardware at least once.
4. **The update is honest about what it did.** `finn-update status --json` must
   report the real `layout`, `booted_slot`, `pending_slot`, `tries_left`. On the
   Dell it currently reports `layout: single` if the partitions are missing, and
   refuses with `policy_refused` — that is correct behaviour, keep it.
5. **Delta updates** (`zstd --patch-from`) are generated when a `--prev-image`
   is supplied. 0.0.1B was published **without** one, so the Dell downloads the
   full 2.0 GB. Consider publishing deltas; the code exists and is tested.
6. **Documentation tells the truth.** `docs/ota.md` currently describes an
   `apply` that works from the desktop. After §2 lands, update it. Also update
   `docs/install.md` and `CHANGELOG.md` for anything user-visible (the repo
   requires a changelog entry per user-visible change).

---

## 7. Users and sudo on FinnOS — fix this too

The user explicitly asked for this. Today there are **five** different ways a
sudo rule gets created, and they disagree:

| Where | What it writes |
|---|---|
| `base/setup.sh:137-146` | `finn ALL=(ALL:ALL) NOPASSWD: ALL` when `FINN_DEV_VM=1`, else `%wheel ALL=(ALL:ALL) ALL`; plus a scoped `finn-oobe` rule |
| `vm/finn-chroot.sh:179-184` | `finn ALL=(ALL:ALL) ALL` + scoped `finn-oobe` |
| `vm/deploy.sh:93` | `finn ALL=(ALL) NOPASSWD: ALL` |
| `tools/finn-oobe-apply:229-235` | `%wheel ALL=(ALL:ALL) ALL` as `/etc/sudoers.d/10-wheel` |
| `apps/settings` `createUser` | adds the user to `wheel` but **never creates a sudo rule** |

Problems to fix:

1. **One policy, one place.** Decide the rule (recommend: `%wheel` requires a
   password; that is what the Dell has) and put it in a single file that every
   installer and the OOBE helper agree on. Restate it once, not four times.
2. **A user created from Settings and marked admin may have no working sudo.**
   `createUser` puts them in `wheel` only. If `10-wheel` does not exist (it is
   only written by the OOBE helper when the *username is not* `finn`), that
   user cannot escalate. Verify and fix.

   *(Historical: `finn-accounts` now writes `/etc/sudoers.d/10-wheel`
   (`%wheel ALL=(ALL:ALL) ALL`, `0440`) when it creates or promotes an
   administrator, and warns instead of rewriting a differing file. See
   `docs/accounts.md`.)*
3. **Empty passwords.** `passwd -d` is used in several paths (`finn-oobe-apply`,
   `Settings createUser`). A passwordless account cannot authenticate for
   `sudo` with a password, and `NOPASSWD` is not written for it. Decide what a
   passwordless account is allowed to do and make the UI match.
4. **`root` is locked** (`passwd -l root`, `finn-chroot.sh:177`) — good, keep
   it. That makes the sudo path the *only* admin path, which is why §2 matters.
5. **Rescue path.** `getty@tty2` is enabled (`setup.sh:213`). Confirm the user
   can reach it and that `sudo` works there (getty does not inherit NNP, so it
   should — verify, do not assume). If it does, that is the documented recovery
   route when the desktop cannot escalate, and it belongs in
   `docs/troubleshooting.md`.

---

## 8. Tests to write (required — the user asked for this explicitly)

Every item below is missing. Add them, and make them fail against today's code
where they describe a bug.

### sudo / session (the blocking bug)
- **`tests/test_base.py`: `finn-session.service` must not set
  `NoNewPrivileges=yes`** if Option A is chosen, with a comment stating that
  the flag is inherited and irreversible and blocks `sudo` in every app.
  If Option B is chosen, assert the helper exists and is referenced by Settings.
- Assert `base/*.service` and `base/airootfs/.../*.service` stay identical
  (extend the existing parity test in `tests/test_release.py:222-231`).
- Assert no unit that is an **ancestor of app launch** sets NNP. Walk the
  launcher chain in `src/session/main.cpp` and assert against the units.

### OTA
- **A real `apply` on a loopback A/B pair** (extend `ota/verify-ab-linux.sh`
  or `tests/test_ota.py`) that asserts, after `apply` + simulated boot:
  - `/boot/grub/grub.cfg` was regenerated from `MENU_CFG`
  - `/etc/grub.d/10_linux` is not executable
  - `/boot/finnos/b/{vmlinuz,initramfs.img}` exist
  - `finn_show_slots` is `1` while armed, `0` after commit
- **`min_version` stepping**: manifest with `min_version` above current must
  refuse with exit 4 and `policy_refused` (partly exists — extend to a real
  published-manifest shape).
- **Delta**: publish with `--prev-image` and assert the delta artifact is
  chosen and applied; assert fallback to full when the delta is corrupt.
- **`finn-update status --json`** on an A/B tree reports the right slots, and
  on a single-slot tree reports `layout: single` and refuses apply with exit 4.
- **`install_menu()` contract**: returns False (never raises) for non-root, for
  a missing `/etc/grub.d`, and for `OSError`. (Partly exists.)

### Users / sudo
- A user created through `createUser(..., isAdmin=true)` ends up able to
  `sudo -n true` **or** the UI says it cannot. Test whichever you implement.
- `tools/finn-oobe-apply` with a non-`finn` username writes exactly one
  wheel rule.
- Passwordless-account behaviour: `passwd -d` users must not be told they can
  authenticate with a password.

### Menu (keep the QEMU-derived guarantees as source tests)
- `ota/grub-ab.cfg` == `MENU_CFG` (exists — keep it).
- Menu contains bare `load_env`; contains no `load_env (` and no
  `load_env $prefix`.
- Slot `menuentry` lines appear **after** the `finn_show_slots` guard.
- No `/boot/vmlinuz root=` anywhere (a slot is a root filesystem).
- The daily entry derives `root=PARTLABEL=$finnos_root_slot` and
  `finn.slot=$finnos_slot_letter`.

### Documents
- `docs/ota.md` must not describe a desktop install path that the code cannot
  perform. Consider a test that greps the install instructions for `sudo` used
  from the desktop until §2 is fixed.

---

## 9. Suggested order of work

1. Fix §2 (NNP). Nothing else can be tested on hardware until this is done.
2. Decide the user/sudo model (§7) and make it one file.
3. Add the tests in §8 that describe what you just changed.
4. Build a new release **from the fixed `main`** (§10), install it on the Dell
   by hand once, and confirm it boots slot B and commits.
5. Only then implement "stays updated" (§6.2).
6. Update `docs/ota.md`, `docs/install.md`, `docs/troubleshooting.md`,
   `CHANGELOG.md` in the same change as the code.

---

## 10. How a release is actually made (verified working)

```sh
# 1. ISO — the OTA slot image is derived from its live root, so it must be
#    built from the exact commit you mean to ship. It is NOT published.
gh workflow run "ISO image" --repo Finn-Technologies/FinnOS --ref main
#    wait; note the run id, then confirm its head_sha is your commit

# 2. OTA release from that ISO artifact
gh workflow run "FinnOS OTA Release (GitHub Releases)" \
  --repo Finn-Technologies/FinnOS --ref main \
  -f version=0.0.1C -f channel=stable -f arch=x86_64 \
  -f rollout=100 -f min_version=0.0.1B \
  -f iso_artifact_run=<ISO_RUN_ID> -f notes="..."
#    needs secret FINN_OTA_SIGNING_KEY (already configured)
```

Bump `VERSION` in the tree and commit **before** step 1 — `make install` writes
it to `/usr/share/finn/version`, which is the file the health check reads and
the file `finn-update status` reports. If they disagree the update rolls back.

Re-publishing the same tag overwrites the assets (`--clobber`); the channel
pointer `ota-stable/latest-<arch>.json` is what clients read, and it is
repointed by the same job.

Verify after publishing (do this, do not trust the green check):
```sh
gh release download ota-stable -p latest-x86_64.json -D /tmp/v --clobber
python3 - <<'PY'
import sys, json
sys.path.insert(0, "src/ota")
from finn_ota.manifest import verify_manifest
from finn_ota import ed25519
m = json.load(open("/tmp/v/latest-x86_64.json"))
verify_manifest(m, [ed25519.decode_public_pem(open("ota/finnos-ota-pubkey.pem").read())])
print(m["version"], m["min_version"], m["artifacts"][0]["size"])
PY
```

---

## 11. Known traps in this tree

- **`ota/grub-ab.cfg` is generated.** Hand-editing it desyncs it from
  `bootmenu.py`; a test fails.
- **The two copies of every unit must stay identical** (`base/` and
  `base/airootfs/`); `base/mkfinniso --check` enforces it.
- **GRUB has no emulator on Arch** (`grub-emu` is not packaged) — use QEMU.
- **`loadenv` module is required** in any hand-built image or `load_env` is a
  no-op and you will chase a phantom bug.
- **A slot is a root filesystem only.** Kernels live on the ESP under
  `/finnos/<slot>/`. Never point an entry at `/boot/vmlinuz`.
- **`NoNewPrivileges` is inherited and irreversible.** It cannot be cleared in
  a child. This is the whole of §2.
- **The lima dev VM is single-slot** and cannot prove an apply.
- Stale Mach-O objects from macOS in `tests/unit` break Linux builds.
