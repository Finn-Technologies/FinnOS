# Base System & ISO Builder (`base/`)

`base/` defines the FinnOS operating system image, systemd services, package manifests, Plymouth boot splash, and the `mkfinniso` ISO builder.

---

## 1. Key Files

For an x86_64 machine with Secure Boot enabled, see the
[owner-signed USB builder](../docs/secure-boot.md) in `base/mkfinnsecure`.
It produces a separate raw USB image for a clean UEFI installation.

- **`mkfinniso` & `profiledef.sh`** build `x86_64` (BIOS + UEFI) and `aarch64` (UEFI, with a 16 MiB FAT16 El Torito helper) ISOs with `iso_label='FINNOS'` and `install_dir='finn'`. Both `native` and `assemble` read the target's SquashFS options from `profiledef.sh` using Bash 4 or newer. Keep XZ enabled in the live kernel. An ARM64 kernel without SquashFS Zstandard support cannot mount a Zstandard-compressed live root. Run `--check` for parity validation.
- **`setup.sh [x86_64|aarch64]`:** Provisions a pacman-based Linux root into FinnOS: removes competing stacks (`xorg-server`, `gtk4`, `gtkmm3`, `qt5-base`), configures `pacman.conf` with clean fallback when `repo.finnos.org` is offline, installs `packages.<arch>`, stages `/etc/finn/ota/pubkey.pem`, and enables systemd units only when their binaries exist.
- **`airootfs/` vs. `installed/`:** `airootfs/` is the live medium overlay; `installed/` holds the branding (`/etc/issue`, `/etc/motd`) copied onto installed machines. Never mix them.
- **Systemd units:** `finn-comp.service`, `finn-session.service`, `finn-user-runtime.service`, `finn-shell.service`, `finn-wallpaper.service`, `finn-greeter.service` (`Alias=display-manager.service`), `finn-login-auth.service`, `finn-recovery.service`, `finn-failure.service`, `finn-growfs.service`, `finn-boot-health.service`, `finn-update-check.service`, `finn-update-check.timer`, and `finn-tmpfiles.conf`.

`finn-session` pulls in `finn-user-runtime` after a login marker and account drop-in exist. A single idle process holds a background logind session for that user. This keeps the runtime directory, bus and PipeWire available when a separate login ends. Only this process opens a PAM session. Desktop applications remain in the broker's cgroup so stopping it still closes them. The runtime service follows broker stops and restarts. It needs no separate enablement or user lingering.

---

Full native ISO builds use the Rust login daemon and session broker by
default. The build host needs Cargo and the locked dependencies from
`rust/Cargo.lock`. A Rust build failure stops image creation. Set
`FINN_IMAGE_SERVICES=classic` for a deliberate classic build. Recovery-only
builds, assembled trees and separately packaged runtimes keep their own
service selection. See [image rollback and verification](../docs/rust-session-services.md#native-installation-images).

Both runtime packages ship the session, user runtime, login, greeter and
Recovery units under `/usr/lib/systemd/system`. The default login policy
lives in `/usr/lib/pam.d/finn-login-auth`. Existing unit and authentication
overrides in `/etc` take priority. Packaging leaves service enablement to
the installer. Both packages install `finn-light` and `finn-dark` and leave
the global cursor alias to `default-cursors`.

Install one desktop package, `finnos-runtime` or `finnos-compose`. Each
owns the IPC directory rule and its system groups. Both register
`/usr/local/lib` in `/etc/ld.so.conf.d/finn-runtime.conf` so the loader
can resolve desktop libraries on a fresh package installation.
`finn-filesystem` 0.1.0-2 and later can accompany either package.
It owns the persistent directories and preserves local changes to
`/var/lib/finn/installed` during upgrades.

The runtime builder copies the current contents of files in the Git index.
Add new source files to the index before packaging. For a source archive
without Git metadata, start from a clean export. The builder excludes local
Rust targets, EFI binaries and common build directories.

Viewer and print previews require Qt PDF. The `qt6-webengine` package supplies
both `Qt6Pdf` and `Qt6PdfQuick`, including the development files used during
configuration. Keep it on build machines and installed images when changing
the default browser.

### Assembling a prepared live system

Use `--mode=native` for a fresh build from the package manifests. To package
an existing FinnOS staging directory, use a separate, fully populated tree
with its original file owners and permissions. The `base/airootfs` overlay
contains configuration files and needs an installed system underneath it.
Keep the output and `TMPDIR` outside the staging directory.
Stage the whole tree on one filesystem. SquashFS can silently leave a
mount point empty or skip files with a different device ID. This also
affects some OverlayFS trees. If assembly reports a skipped path, unmount
any nested filesystems and copy the prepared system to a single staging
filesystem with ownership, permissions, links and extended attributes intact.

```sh
sudo base/mkfinniso --mode=assemble --arch=aarch64 \
  --live-root=/srv/finn/live /srv/finn/installer.iso
```

Assembly reads `boot/vmlinuz-linux` and `boot/initramfs-linux.img` under the
prepared root. Supply `--kernel` and `--initramfs` to select a matching pair
elsewhere. The build host needs Python 3.9+, SquashFS tools, xorriso,
mtools and dosfstools. ARM64 also needs GRUB with ARM64 modules on the host
or in the prepared tree. Check that the kernel, modules and initramfs come from the same build.
Assembly checks the CPU headers, installer scripts, package database and
pinned OTA key. It preserves the prepared system and its service accounts.
The disk partition carries systemd-boot, the menu, kernel and initramfs.
The x86_64 optical entry uses the same partition. ARM64 uses a separate
16 MiB GRUB image for optical boot. On x86_64 a matching set of syslinux files
also enables legacy BIOS boot. The builder reports when it writes UEFI only.

When assembling media with a supplied initramfs, the builder checks the
archive for the exact `hooks/archiso` entry. A loop-mount helper alone
cannot locate the live root. If `lsinitcpio` is unavailable, the build stops
unless the operator explicitly accepts unverified media with
`FINN_ALLOW_UNVERIFIED_INITRAMFS=1`. A failed inspection still stops the build.

The builder writes the new ISO beside its destination, then renames it into
place after the build succeeds. Allow space for both images during an update.
Choose a regular output file. Symbolic links, directories and device nodes
are rejected.

## 2. Seat management

The packaged `seatd` service uses a private runtime directory. Its view of `/run` maps to `/run/seatd` on the host. This lets the daemon create its socket with `ProtectSystem=strict` enabled. The `finn-seatd.conf` tmpfiles rule links the standard client path `/run/seatd.sock` to that socket. Keep the service drop-in and the tmpfiles rule together when building an image or a runtime package.

After an upgrade, reboot and check `systemctl is-active seatd` and `test -S /run/seatd.sock`. The greeter can appear even if the daemon failed. Check `journalctl -b -u seatd` for socket errors.

## 3. Rules & Checks

On x86_64, the live and installed profiles include Intel and AMD updates in
the early uncompressed part of the initramfs. The microcode hook precedes
hardware detection so the build host cannot narrow the selection. The signed
Recovery and installed kernel images each embed the live initramfs. The
kernel selects any matching update at boot. The aarch64 profiles skip this hook.

The image retains German and Turkish gettext, Qt and WebEngine resources
when supplied by the packages. Qt uses the embedded FinnOS catalogs for
desktop strings. To keep both boot paths within the release asset limit,
the source archive omits local captures, build caches, the screenshot index
and documentation PNGs. Product artwork and drivers stay on the image.
The package profile omits Python bytecode caches. Python loads the source
and can regenerate the cache where it has write access.

In a Git checkout, native ISO builds stage the current contents of tracked
files in the system overlay and source tree. Add new files to the index
before building. A clean source export also works without Git metadata.
Python 3 restores execute permissions for scripts in the source payload.

Native builds stage the system overlay and the source archive under the
builder process identity (root). File owners from the checkout do not
carry over to the target. Package service data keeps its own owner.
The [directory enrollment tool](../docs/directory-login.md) and its PAM
template have a root-controlled copy in `/usr/local/libexec/finn-school/`.

The native ARM64 build generates the live console locale after applying
the overlay and checks that it uses UTF-8. To test a German PC keyboard
in the live text console, run `loadkeys -u de-latin1`, type `yzäöüß@€`
and clear the line with Ctrl+U. The installed system uses the language
and keyboard layout from its own configuration.

The ARM64 image includes the public keyring for its package builders.
Offline installation initializes trust on the destination disk. Each
machine keeps its own local key. See [package sources](../docs/repo.md)
to enable the optional FinnOS channel.

Both generic ISO profiles carry the SMB and NFS mount helpers. A
[managed installation](../docs/managed-install.md) can configure shares
offline. The helpers need no local file server or preconfigured credentials
in the image.

Profile tests set `FINN_SKIP_LIVE_SUITE=1` while using a stub image builder.
This skips compilation even when the host has Qt. Leave it unset for real
media. The builder rejects it with `FINN_REQUIRE_LIVE_RECOVERY=1`.

On standard installation media the graphical session uses tty1. Both GRUB and systemd-boot direct the installer log to the live serial console at 115200 baud (`ttyS0` on x86_64, `ttyAMA0` on aarch64). The console logs in as root and starts the command-line installer. Treat access to that console as physical access. A boot with `finn.disk=` runs the unattended installer on tty1 alone. The installed system removes the live login overrides.

For Intel MacBooks with a T2 chip, see the [signed T2 build instructions](../docs/apple-t2.md#build-the-image). The optional `--t2` profile requires a native x86_64 builder and a signed package repository.

- **Unit parity:** Every systemd unit in `base/` must match its copy in `base/airootfs/etc/systemd/system/` byte-for-byte. Run `base/mkfinniso --check` after editing any unit.
- **Boot splash:** Standard kernel entries pass `quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles` (72×72 white Finn mark on `#0B0E14`). Passing `finn.recovery` starts `finn-recovery.service` (`recovery-mode`) instead of `finn-comp.service`.
- **Build an ISO:**
  ```sh
  sudo base/mkfinniso finnos.iso
  ```
