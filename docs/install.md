# Install & Base Image

How FinnOS builds its live ISO, installs offline onto a target disk, configures a base system, and manages its systemd units.

## Supported architectures

FinnOS supports **`x86_64`** and **`aarch64`** only (`base/packages.x86` and `base/packages.arm` are compatibility symlinks; `base/mkfinniso`, `base/profiledef.sh`, and `base/setup.sh` reject 32-bit architectures).

## Live ISO & Offline Recovery Mode

The live ISO boots directly into graphical **FinnOS Recovery Mode** (`finn-recovery.service` on `tty1`, `apps/recovery-mode/`), backed by the pure C++20 `recovery_engine` (`src/recovery/`) and `vm/finn-install.sh` + `vm/finn-chroot.sh`.

- **100% offline installation**: Installs from local unpacked live `airootfs`, `airootfs.sfs` (`unsquashfs`), an on-disk `FINNOS_RECOVERY` partition, or a `.tar.zst` rootfs with FIPS 180-4 SHA-512 sidecar verification and zero network calls (`--offline-only`).
- **Partition tables & firmware**: Supports **UEFI** (`finn-boot` / `systemd-boot` or GRUB UEFI) and **Legacy BIOS** (GRUB BIOS, auto-carving `bios_grub` on GPT), on both **GPT** and **MBR** disks (automatically creating extended + logical partitions when 3 MBR primaries exist). The table follows the firmware: GPT on UEFI, MBR on Legacy BIOS.
- **Recovery session**: Select a tool in the right list and press Next. Terminal, Network, Keyboard, Restart and Shut Down follow the five recovery tools. Restart and Shut Down take effect when you press Next. System Logs shows firmware, installation media and detected systems. Escape returns to the previous page outside installation progress. Ctrl+Alt+T toggles Terminal. On a GRUB-backed machine GRUB is only a hidden chainloader (`GRUB_TIMEOUT_STYLE=hidden`), so the machine boots straight into FinnOS like macOS does; holding Shift at power-on reveals the menu, whose `Recovery` entry starts this session (`finn.recovery`). `finn-boot`/`systemd-boot` machines get the same `Recovery` entry.
- **Install modes**
  - **Erase disk · A/B rollback** is the default. After boot space and optional offline Recovery, each system slot gets 35% and `/data` gets the remaining 30%. On a 40 GiB disk without Recovery each slot is about 13.6 GiB before formatting. Only the active slot appears as `/`. Compare `lsblk -o NAME,SIZE,PARTLABEL,MOUNTPOINTS` with `df -h /` to distinguish disk, partition and filesystem sizes.
  - **Erase disk · Single system** uses the remaining space for one root filesystem after boot and optional Recovery. This disables A/B updates and rollback. Both erase choices destroy existing data. The installer cannot convert a running A/B system in place.
  - **Lower-tier storage** (eMMC, SD, and non-rotational USB under 64 GiB) uses this single-system layout from **8 GB** (8,000,000,000 bytes, about 7.45 GiB) with a **256 MiB** EFI partition. The desktop floor stays **12 GiB**, and A/B stays **14 GiB** with a 1024 MiB EFI partition. A USB hard disk, and a USB SSD of 64 GiB or larger, stay on the desktop floor. A drive smaller than its floor is refused before it is erased. Physical eMMC and SD boot is not verified on bare metal.
  - **Multi boot**: non-destructive install alongside Windows/macOS/Linux, using unallocated space or shrinking an existing NTFS/ext4/btrfs partition (protecting trailing Windows Recovery partitions and handling 100 MiB Windows ESPs by switching to GRUB UEFI at `/boot/efi`).
  - Target Partition install, data-preserving Reinstall, Bootloader Repair, Visual Disk Utility, System Logs, World Keyboards, Wi-Fi, and an embedded PTY terminal remain available from the recovery hub and `finn-install.sh --mode`.
- **First-boot OOBE separation**: Recovery Mode collects zero personal user/hostname/timezone details — those are handled once on the first normal boot by `finn-oobe` (`tools/finn-oobe-apply`).
- **Preinstalled Homebrew**: Live ISOs built by `base/mkfinniso` stage Homebrew at its canonical Linux prefix (`/home/linuxbrew/.linuxbrew`, supporting precompiled bottles on both `x86_64` and `aarch64`) via `scripts/install-homebrew.sh`, along with `/etc/profile.d/homebrew.sh` (non-root guarded) and `finn-session.service` `PATH` integration so `brew` works immediately in Terminal and login shells. During first-boot OOBE, `tools/finn-oobe-apply` transfers ownership of `/home/linuxbrew` to the newly created primary account; data-preserving reinstall preserves an existing Homebrew prefix or seeds it if absent.

## Building the live ISO (`base/mkfinniso`)

```sh
base/mkfinniso --check                         # validate profile, boot menus, branding, and unit parity
base/mkfinniso --check --arch=aarch64          # validate the ARM64 profile too
sudo base/mkfinniso --arch x86_64              # native mkarchiso build
sudo base/mkfinniso --arch aarch64             # native ARM64 UEFI ISO (requires an aarch64 host)
```

`mkfinniso` also supports `--mode assemble` (`xorriso` + `mksquashfs` from caller-supplied kernel/initramfs). On `x86_64`, the ISO includes both `bios.syslinux` and `uefi.systemd-boot`; on `aarch64`, `uefi.systemd-boot` only.

## Converting an existing minimal base (`base/setup.sh`)

```sh
sudo base/setup.sh
```

`base/setup.sh`:
1. Removes unwanted legacy toolkits (`xorg-server`, `gtk4`, `qt5-base`) if present (`gtk3` is permitted solely for `xdg-desktop-portal-gtk` Flatpak/browser portals, styled by `assets/themes/FinnOS/gtk-3.0/`).
2. Configures `/etc/pacman.conf` with `[finnos]` (falling back cleanly to offline/standard repos if `repo.finnos.org` is unreachable).
3. Installs base packages from `base/packages.<arch>` (including `qt6-*`, `mesa`, `pipewire`, `networkmanager`, `bluez`, `flatpak`, `fuse3`, `plymouth`, `xdg-utils`, Homebrew prerequisites `base-devel`/`curl`/`git`/`procps-ng`/`file`, plus `wine` and guest tools `open-vm-tools` / `virtualbox-guest-utils-nox` / `qemu-guest-agent` on `x86_64`).
4. Installs Homebrew at `/home/linuxbrew/.linuxbrew` (owned by `finn`, handed off during OOBE) and wires `/etc/profile.d/homebrew.sh` and `/etc/bash.bashrc`.
5. Installs branding, Plymouth `finnos` theme, `/etc/sudoers.d/10-wheel` (`%wheel ALL=(ALL:ALL) ALL`), `/etc/sudoers.d/finn-oobe`, and systemd units — enabling the graphical session only when the required FinnOS binaries exist.
6. Leaves `NOPASSWD` sudo disabled unless `FINN_DEV_VM=1` is explicitly set (which writes `/etc/sudoers.d/20-finn-dev` for `finn`). Administrator accounts provisioned via OOBE or **Settings → Users** are placed in `wheel` and require a password so `sudo` authentication works.

## Systemd units (`base/` and `base/airootfs/etc/systemd/system/`)

Both copies are compared by `base/mkfinniso --check` and must never drift:

| Unit | Role |
|---|---|
| `finn-comp.service` | Starts `finn-comp` (Qt 6 Wayland compositor) as root (`ConditionKernelCommandLine=!finn.recovery`) |
| `finn-recovery.service` | Starts `recovery-mode` directly on `tty1` when `finn.recovery` is passed on the kernel cmdline |
| `finn-login-auth.service` | Starts the root login service: PAM, `/run/finn/login.sock`, the login marker and the session drop-in |
| `finn-greeter.service` | Starts `finn-greeter` as the unprivileged `greeter` account; `display-manager.service` alias |
| `finn-session.service` | Starts `finn-session` user broker as the signed-in account (`finn` before OOBE) |
| `finn-shell.service` | Starts `finn-shell` desktop System UI as the signed-in account (`finn` before OOBE) |
| `finn-wallpaper.service` | Starts `finn-wallpaper` (`background` layer) as the signed-in account (`finn` before OOBE) |
| `finn-failure.service` | Rescue fallback if the compositor fails |
| `finn-boot-health.service` | Verifies healthy boot (`finn-comp`, `finn-session`, `/run/finn/wayland-0`) and commits OTA A/B slot |
| `finn-update-check.service` / `.timer` | Periodic OTA update check via `finn-update` |
| `finn-tmpfiles.conf` | Creates `/run/finn` (`0775 root:finn`) and `/run/finn/state` (`0775 root:finn`) |

## A/B OTA updates & first-party repository

- **A/B OTA updates** are implemented in `src/ota/finn-update` (`docs/ota.md`), supporting `systemd-boot` and `GRUB` slot switching with Ed25519 manifest verification and `zstd` deltas. The release public key ships as `ota/finnos-ota-pubkey.pem` and is installed to `/etc/finn/ota/pubkey.pem`; `finn-update-check.service` is disabled without it, so a build with no key says so and checks no channel. The private half is held outside the tree and is only present as the `FINN_OTA_SIGNING_KEY` repository secret.
- **First-party `[finnos]` repo tooling** lives in `repo/` and `base/pkgbuilds/` (`docs/repo.md`). `https://repo.finnos.org` and `base/pkgbuilds/finnos-keyring/finnos.gpg` are placeholders until hosted infrastructure and production GPG keys are provisioned.
- **Verified boot**: UEFI Secure Boot, `dm-verity`, and TPM2 sealing are not yet implemented.
