# A/B Over-the-Air (OTA) Updates

FinnOS ships an Ed25519-signed A/B slot updater (`finn-update` in `src/ota/finn-update` + `src/ota/finn_ota/`), supporting resumable HTTP Range downloads, `zstd --patch-from` binary deltas, and automatic boot-failure rollback.

---

## 1. Architecture & State

- **Partitions:** `FINNOS_A`, `FINNOS_B` (immutable OS slots written by block/image update), and `FINNOS_DATA` (persistent user/system data).
- **Configuration & Trust:**
  - Config: `/etc/finn/ota.conf` (default repo `Finn-Technologies/FinnOS`, channels `stable` / `beta` / `dev`, default `3` boot tries).
  - The update service creates `/var/lib/finn/ota` before applying its read-only system mount policy. On a fresh installation, the first check can write state there without an earlier manual check.
  - Public trust key: `/etc/finn/ota/pubkey.pem` (staged from `ota/finnos-ota-pubkey.pem` by `make install`, `base/setup.sh`, `base/mkfinniso`, and `vm/finn-chroot.sh`; `finn-ota-trust-key` installs/rotates it).
- **Boot Backends:**
  - **UEFI (`SystemdBootBackend`)** uses BLS `+tries` counters. On systemd-boot the installer’s console options carry over and a sorted `finnos-?.conf` default keeps both slots eligible. A trial sorts first until its counter reaches zero. An exact EFI default could otherwise override an exhausted counter. During the trial, `systemd-bless-boot.service` is masked on the kernel command line so only the FinnOS health check or an explicit commit can confirm it. The FinnOS picker follows a stable ID such as `finnos-b.conf` as `finnos-b+2.conf` becomes `finnos-b+1-1.conf`. It also accepts literal filenames for one-shot choices made by earlier updaters.
  - **BIOS / GRUB (`GrubBootBackend`)** uses `grubenv` and the menu in `ota/grub-ab.cfg`. A BIOS boot uses this backend even on a disk that also has UEFI entries. The client checks both kernel pairs and the generated menu before selecting a trial. GRUB boots the confirmed slot if it cannot save the decreased counter. Automatic fallback clears the pending selection and hides the extra slot entries.
- **Systemd Units:**
  - `finn-update-check.timer` / `.service`: checks for updates 5 minutes after boot and every 6 hours (gated on `/etc/finn/ota/pubkey.pem`).
  - `finn-boot-health.service` follows the session broker and uses its first-setup and login condition. Time at the greeter leaves a trial slot pending. Signing out stops a pending check. The next login starts a new check with its own deadline. After login, `finn-update health-check --wait 60 --commit --json` requires a valid installed version, active compositor, broker and shell services, and a Wayland socket that accepts connections. A missing service or a stale socket leaves the trial unconfirmed. The bootloader rolls back when the trial budget runs out. The version-only `--skip-systemd` test mode can commit only on the fake backend.
  - During an A/B upgrade from 0.0.2 or 0.0.3, the current updater moves the enabled health check from `graphical.target.wants` to `finn-session.service.wants` in the new slot. The original slot keeps its own startup order. A fresh installation enables the check during provisioning. For a manual upgrade of an enabled unit in place, run `systemctl reenable finn-boot-health.service` after installing the new file.

---

Check `finn-update status` before applying another update. During a trial the
other slot holds the last confirmed system. The updater refuses a second
write until the trial has been committed or the previous system is running
again after rollback. A final attempt with zero tries left can still be
confirmed before reboot. The GRUB menu accepts one to three attempts.

Apply, download and boot selection changes take an exclusive lock in
the update state directory. The client uses the signed uncompressed
size to choose a private staging directory. If space is tight it can
unpack on `/data` after checking the FINNOS_DATA partition is mounted
there. It leaves 64 MiB of headroom, rejects output larger than the
declared size and removes the temporary directory on exit.

The block writer requests exclusive access, checks the image against the
partition capacity and verifies the ext4 image before copying. It then
flushes the device and checks the filesystem and resize results before
arming the trial. A failed write leaves the confirmed slot selected.

### Preparing an installed slot

When assembling an ISO from a prepared root, refresh both the installed
`finn-update` and the copy in `/opt/finnos/src/ota`. The build checks both
against the source tree along with the GRUB menu and boot health unit.
Mixing revisions can make the desktop and administrator see different
bootloader state.

Before writing a partition the updater checks that both slot labels, the
mounted root, the boot partition and the data partition belong to the same
disk. The new root keeps the slot’s original filesystem UUID so Recovery
can still find it. After preflight and before changing the partition,
the client retires the previous UEFI entry or GRUB version record so a
partial write cannot be selected for rollback.
The client keeps the other entries in `/etc/fstab`, local account IDs, machine identity,
system settings, enabled services and network profiles. New service accounts
and groups get separate records even if the local file lacks a final newline.
Staging stops if IDs conflict or the image version differs from the signed release.
The client regenerates locales and the initramfs in the new root and
publishes its own kernel and initramfs under `/boot/finnos/<slot>/`.
File and loop-device simulations use a private boot tree with a seed kernel.

When upgrading from 0.0.3 or earlier, the client keeps the new image's
[display helper rule](display.md) if the site has no local file of that name.
An existing `/etc/sudoers.d/finn-display` takes precedence, including an empty
file. Removing the rule on later releases also keeps it disabled. Managed
printer setup retains its local service preset. The slot image builder
removes temporary first-boot and development privileges.

Before replacing the inactive system and again before scheduling a trial,
the updater checks that the running slot still has its kernel and initramfs.
UEFI also requires a confirmed boot entry for that slot.

If an older updater left slot B pending with all attempts remaining,
run `sudo finn-update status` with the current client. With access to the
EFI partition it names any missing trial boot file. If A is both the
confirmed and running slot and B is pending with missing files, run
`sudo finn-update rollback` to cancel that trial. Check that the pending
slot is clear, then apply the signed update with the current client.
Each slot needs the kernel and initramfs that match its own system.

The EFI client records slot versions and the current trial in
`/data/.finn-slots.json`. GRUB publishes just the version and trial fields
and boot ID to `/data/.finn-grub.json`. Only the bootloader environment
controls GRUB updates. A signed-in user can check the bootloader and
remaining attempts from these records and the firmware counters or the
GRUB trial’s `finn.tries_left` kernel parameter while the boot partition
stays private. A missing counter during a trial is reported as `null`.

New installations mount `/data/home` at `/home`. On older installations
with home directories on the root filesystem, leave enough room on
`FINNOS_DATA` for a copy. During the first trial boot, before login, the
new system mounts the previous slot read-only, copies its home directories
and publishes the shared directory after the copy succeeds. The original
directories remain on the old root. A conditional `home.mount` unit on that
root uses the completed shared copy during rollback. An unrelated existing
`/data/home` stops migration. Back up user files before applying an update.

## 2. CLI Reference (`finn-update`)

Settings runs the installed system updater and offers the password prompt
again after a failed noninteractive elevation. On 0.0.1A, the desktop session
blocked privilege changes. For that build, sign in on the second console
(Ctrl+Alt+F2) and check `finn-update status` and `sudo -v` there. Confirm
an A/B layout and a verified update before applying it.

```sh
finn-update status [--json]            # Show active slot, version, channel, and pending state
finn-update check [--json]             # Query ota-<channel>/latest-<arch>.json and verify Ed25519 signature
finn-update download [--json]          # Download delta or full artifact with HTTP Range resume
sudo finn-update apply [--json]        # Write inactive slot and arm next-boot tries (Settings runs via sudo -S)
sudo finn-update commit                # Mark current slot healthy
sudo finn-update rollback              # Switch boot target back to the previous slot
finn-update health-check --wait 60 --commit --json
finn-update config                     # Show/update channel and repository settings
finn-update simulate-boot              # Dry-run boot-counter state machine (testing)
```

---

## 3. Release Publishing & Verification (`ota/`)

- **Generate signing keys (must live outside the git repository):**
  ```sh
  ota/keygen --out-dir /secure/path/outside/repo
  ```
- **Build slot image from an ISO:**
  ```sh
  sudo ota/build-slot-image --arch x86_64 finnos.iso out/target.img
  ```
  Build on Linux with xorriso, squashfs tools, Python 3, e2fsprogs and
  zstd. Root access preserves file ownership, modes and capabilities.
  The builder takes the kernel and module tree from the medium, uses
  the installed initramfs configuration and removes the live login,
  installer and boot hooks. It verifies the filesystem and compression
  before replacing `out/target.img.zst`. Set `FINN_SLOT_COMPRESS=0`
  for a raw image. A slot still needs the destination machine's accounts,
  mounts and initramfs before it can boot.
- **Sign & publish manifest + artifacts:**
  ```sh
  ota/publish --version 0.0.3 --channel stable --arch x86_64 --image ... --key ... --base-url ... --out-dir ...
  ```
  CI automates publishing via `.github/workflows/ota-release.yml` (draft creation) and `.github/workflows/scheduled-release.yml` (manual verification and activation).
- **End-to-end Linux loopback verification (run in CI):**
  ```sh
  sudo ota/verify-ab-linux.sh
  ```
  The script uses temporary ext4 images for both boot backends. It checks delta updates, signature verification and rollback. With root and `losetup` it also writes a separate loop device and checks that the filesystem grows to 24 MiB. An unprivileged run skips that last step. Test boot directories leave the host GRUB configuration untouched.

See [repo.md](repo.md) for the companion `[finnos]` pacman repository.
