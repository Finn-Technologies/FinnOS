# Virtual Machines & Offline Installer (`vm/`)

`vm/` contains the development VM scripts for macOS, Windows, and Linux hosts, plus the offline-first FinnOS disk installer (`finn-install.sh`, `finn-chroot.sh`).

For AI agent and MCP-over-SSH setup, see [docs/mcp-and-vm.md](../docs/mcp-and-vm.md).

---

## 1. Development VM Workflows

### Apple Silicon macOS (Lima + QEMU/HVF)
Install the command line developer tools and run `brew install lima qemu mtools`. Start the development VM with
```sh
vm/dev.sh
```
Creates (or reuses) the `finnos` Lima instance defined in `vm/lima.yaml` (`aarch64`, 4 vCPUs, 6 GiB RAM, 30 GiB disk, `virtio-gpu` Cocoa display), upgrades the base cloud image in a single transaction, configures `eglfs_kms`, deploys the current tree, then watches for edits and redeploys automatically. Stop the watcher with `Ctrl-C`. The shell watcher uses `find` and `cksum`, with no extra host package. `FINN_WATCH_INTERVAL` and `FINN_WATCH_QUIET` tune its polling and save debounce in seconds.

For a newly created instance, `lima-boot.py` builds the ARM FinnOS loader and gives the pinned builder disk a standard EFI fallback entry. This also boots on firmware without a built-in EFI shell. The original disk is retained as `disk.before-finn-boot`. Existing instances are left alone. To retry a failed setup, use a fresh instance name. A builder boot is separate from testing installed FinnOS media.

Use `FINN_LIMA_NAME=preview vm/dev.sh` to select a different instance for the entire session. Edits saved during a build trigger another deploy after the files settle. If a build fails, the watcher stays active and retries on the next edit, including after a failed first build. Run `vm/lima-setup.sh` directly to deploy once.

The first deployment installs Git in the guest so the Homebrew installer can fetch its files. An existing Homebrew installation is reused.

To deploy or screenshot again:
```sh
DIR="$(limactl list --format '{{.Dir}}' finnos)"
export FINN_HOST="lima-finnos" FINN_SSH_OPTS="-F $DIR/ssh.config"
vm/deploy.sh
vm/shot.sh out.png
```

### x86_64 VMware Workstation / Fusion
```sh
vm/create-dev-vm.sh [vm-name] [finnos.iso]
```
Creates a BIOS x86_64 VM (`4 GB` RAM, `2` vCPUs, `32 GB` VMDK, SVGA3D enabled unless `FINN_VM_3D=0`). Once FinnOS is installed and SSH is enabled, deploy with `FINN_HOST=finn@<vm-ip> vm/deploy.sh`.

### Deploying, Restarting & Capturing
Default target is `FINN_HOST=finn@10.211.55.6` (`FINN_REMOTE=~/finnos`):
- `vm/deploy.sh [--no-restart]` — tar-streams the repo, installs build dependencies, runs `make` and `sudo make install`, builds `libfinn_wl_clamp.so`, installs units/branding, and restarts the active session/greeter.
  The source transfer supports BSD and GNU tar. In a checkout it honors Git
  excludes, includes new local sources and skips untracked top-level Markdown
  files. It leaves existing guest files in place when a source disappears.
  Quote a remote home path, for example
  `FINN_REMOTE='~/FinnOS dev' vm/deploy.sh --no-restart`. If the guest package
  database is locked, deployment stops before syncing. Wait for its package
  operation to finish and retry.
  A restart uses the signed-in account for audio and checks each required
  service separately. It checks the greeter on a signed-out machine and the
  desktop during first-run setup or an active login. A login marker that no
  longer matches its account stops the restart.
  Repeated deploys preserve the installed-app list and existing sudoers
  entries. The developer account starts with a locked password and gets
  passwordless sudo on creation. Keep this VM private. The display rule
  permits the `finn` group to commit a reported mode. The login service,
  greeter and Recovery must all install and enable successfully.
  Set `FINN_SKIP_HOMEBREW=1` locally to skip the optional Homebrew step.
- `vm/restart-compositor.sh` — restarts `finn-comp` on the VM.
- `vm/shot.sh [out.png]` — captures the desktop via `grim` (fallback: `/run/finn/state/capture-request`).
- `vm/test-boot.sh [finnos.iso] [seconds]` — boots an `x86_64` ISO under QEMU and waits for systemd on `ttyS0`.
- `finn-emulator check | backends | report` — probes available host emulation backends honestly.

---

## 2. Offline Installer (`finn-install.sh`, `finn-chroot.sh`)

Recovery opens in German on a system with a German locale and in English
otherwise. To select German on live media, append `finn.recovery.lang=de`
to the Recovery boot entry. Use `finn.recovery.lang=en` for English. The
last recognized option wins. When launching the program directly,
`recovery-mode --language de` or `--language en` overrides the boot option.
This controls the Recovery interface, including proposed disk changes,
erasure warnings and installer progress. Scroll through long plans with
Page Down and Page Up. Review the target device before confirming.
Language selection leaves the keyboard layout, installed language, device
names and original output from system tools unchanged.

In the keyboard picker, search by the displayed name, original system name
or layout code. Press Return on an exact match such as `Deutsch`, `de` or
`tr`. Regional layouts stay separate. A layout without a German name
keeps its system name.

With an explicit `console=ttyS0,115200` on x86_64 or `console=ttyAMA0,115200` on ARM64, the installer mirrors progress once to the writable serial port and carries the console into the installed boot entry. The live image permits root access through that port. Keep it private. The installed serial console requires a login.

Installs FinnOS from the live squashfs or `FINNOS_RECOVERY` partition without requiring network access. Supports `clean`, `dualboot-resize`, `dualboot-free`, `partition`, `reinstall`, `repair-boot`, and `--ab-slots` (`FINNOS_A`, `FINNOS_B`, `FINNOS_DATA`), configuring UEFI (`finn-boot` / systemd-boot or GRUB) and BIOS GRUB plus `os-prober` dual-boot entries.

Fresh A/B installations bind `/data/home` to `/home` before creating
accounts. Both slots then see the same user files. The installer stops
if it cannot mount the data partition or the shared home directory.
Existing installations keep their current mount layout.

For offline installations, the live installer checks FinnOS identification,
the CPU type of Bash and systemd, kernel module metadata and the package
database before changing storage. This also applies to an explicit
`--image` directory, SquashFS file or tar archive. A checksum mismatch
stops installation when a SHA-512 sidecar is present. Choose trusted
media. Inspecting the contents alone cannot authenticate a source.
Startup repair uses the installed system and its own kernel checks.

The installer estimates the space needed after extraction and checks it
before erasing or shrinking a partition. A/B has a 14 GiB layout minimum.
The actual minimum depends on the image and whether you request a local
Recovery copy. Each slot reserves room for a download. The data partition
must also hold an unpacked update. The installer reports the required
disk size if the selected layout is too small. Leave extra room for user
files, applications and future updates.

When the installation media includes the updater source, the installer
refreshes `finn-update` and its modules together even on a prebuilt desktop.
An A/B installation requires a working command and enables boot health
checks with the session broker. The next boot reports the active bootloader
through `finn-update status`.

An offline reinstall keeps the existing machine ID, root shell profiles
and local console settings. It removes the live image’s automatic login
overrides. A fresh installation also removes the image’s machine ID so the
new system creates its own identity on first boot.

**Omitting `--mode` selects `clean` and erases the chosen disk.** Specify the mode explicitly in scripts. The installer rejects duplicate storage fields, unknown modes, mismatched partition options and incomplete free-space ranges. Provide sizes and offsets in whole positive decimal MiB. Use `--ab-slots` only with a clean GPT installation. Recovery and the command-line installer both require a known disk capacity before erasure.

Use `--yes` with an explicit `--disk`. A command with arguments ignores
boot-time installation choices, including `finn.yes` and `finn.ab`. The
automatic invocation without arguments accepts one `finn.disk=` target.
It requests confirmation unless `finn.yes` is also present. With no named
target the interactive prompt lists unmounted writable disks and omits
the installer image, optical drives, loop devices and RAM disks. Every
selection still goes through the storage checks below.

Use one host label for `--hostname` and a time zone such as
`Europe/Istanbul` for `--timezone`. Before partitioning, the installer
checks the zone file in the unpacked image or, for a compressed image
or network install, on the live system.

For `dualboot-free`, `--free-start-mb` is inclusive and `--free-end-mb` is exclusive. Both values must fit inside one current free region. Omit both to select the largest suitable gap. Recovery rounds the start up and the end down to whole MiB. The installer checks byte boundaries again with `parted` and reserves space for any required boot partitions before writing.

Back up existing systems before resizing. For `dualboot-resize`, `--resize-mb` is the desired filesystem size. The installer keeps a 4 MiB margin before aligning the partition end. It checks the partition table against the kernel, checks MBR capacity and verifies the resulting space before formatting. NTFS needs a clean Windows shutdown with Fast Startup disabled. The installer tests the exact byte count with `ntfsresize --no-action` and leaves any pending Windows check intact. An ext filesystem check requiring a reboot stops the resize. Btrfs resizing supports single-device volumes only.

For each partition added to an existing table, the installer waits for device discovery and requires exactly one new partition with the previous entries still present. If discovery is ambiguous, it stops before formatting. The partition table may already have changed. Inspect `lsblk` and the partition boundaries before retrying.

Run from separate media. Unmount all filesystems on the target disk, close active mappings, and disable swap on it before starting. Keep the installation mount point (normally `/mnt`) and its subdirectories free of mounts. The installer checks these conditions with or without `--yes` and leaves existing mounts and swap alone. Both `--root-part` and `--resize-part` must identify a partition on the selected disk.

For UEFI, select an EFI System Partition (GPT EFI type or MBR `0xef`). A label such as `EFI` on a data volume does not qualify. Sharing requires FAT and an idle disk. A second internal disk can supply a shared ESP. Use `--esp-action share-boot-efi` to keep kernels off a small ESP. The installer mounts EFI with `umask=0077`. It only accepts `--esp-action format-esp` for a verified blank EFI partition on the target disk, and never on T2 Macs. Back up a damaged ESP and recover its contents separately. Boot partitions, extended containers and FinnOS recovery partitions are excluded from root and resize targets.

Before sharing an existing ESP the installer checks its contents read-only. When the boot files belong to another OS or there is less than 256 MiB free, it uses a separate GRUB directory and keeps the FinnOS kernel on the root filesystem. The ESP needs at least 8 MiB of free space. A boot tree belonging to the selected FinnOS root can stay at `/boot`. Conflicting FinnOS entries and A/B system volumes require separate recovery.

In Recovery, select **Repair Startup** and use the right arrow to continue. A checkmark identifies the selected row. The scan for recognized volumes and the firmware status view are read-only. To change startup files, choose **Reinstall FinnOS bootloader**, select a root partition and confirm the review. No repair target is preselected. An unsuccessful scan or invalid plan leaves the live system's EFI partition alone.

Recovery shows the completion screen only after a successful exit and the matching `FINN_INSTALL_COMPLETE` or `FINN_BOOT_REPAIR_COMPLETE` message. If the installer cannot start, fails or exits without confirmation, Recovery opens the log. Use Back or Escape to return to the main menu and check the disk layout before retrying. An interrupted installation may already have changed the disk. Navigation stays locked while the installer runs.

At confirmation Recovery probes the selected disk and any disk supplying a shared EFI partition again. A change to the device, partition layout or proposed actions requires a new review. When Linux exposes disk sequence numbers, Recovery passes them as `--disk-seq` and `--esp-disk-seq`. The installer checks them again after image verification, before changing storage.

Recovery excludes drives backing the running root and boot filesystems, including their mapped devices. After the live system copies its image into memory, Recovery and the installer still protect ISO 9660 media matching the boot label. A regular data partition with the same label remains selectable.

For `repair-boot` and `reinstall`, choose the existing ext4 or Btrfs FinnOS root. Before changing EFI, the installer mounts the root read-only with journal or tree-log replay disabled, checks its UUID and FinnOS identity, and checks the T2 profile when applicable. An unreadable root or missing FinnOS identity stops the operation. UEFI repair requires an existing ESP or sufficient unallocated space for a new one.

If the boot kernel is missing, repair looks for one installed kernel with its matching module tree. On ARM64 it can also restore the package's `Image` after checking its SHA-256 digest against the installed package manifest. A copy from the live system requires matching module releases on both systems. Recovery stops before creating or formatting an EFI partition if it cannot identify a suitable kernel. Intel T2 repair uses the installed T2 package and its own boot checks.

Repair and reinstall update the UUIDs of the selected root and EFI filesystems in `/etc/fstab`. They retain other entries, including separate home volumes, swap and managed network shares. Recovery supports a single root with an optional FAT EFI partition at `/boot` or `/boot/efi`. Conflicting entries or a separate non-FAT boot partition require manual review before proceeding.

On GPT disks booted in legacy BIOS mode, GRUB needs a dedicated BIOS Boot partition. The installer recognizes its GPT type and checks that it has no filesystem and at least 1 MiB of space. If missing, Recovery offers to create one in 2 MiB of aligned unallocated space. For manual installs, pass `--need-bios-boot` after reviewing the layout. Repair and reinstall leave the existing root partition boundaries intact.

Disk Utility creates a partition only in an aligned, contiguous free region on an existing GPT or MBR table. The slider’s last position fills the largest usable region. Earlier positions select whole GiB. Confirm the exact size in MiB and filesystem before creating the partition. EFI creates a 512 MiB system partition, while FAT32 creates a data volume.

Disk Utility checks the disk and free space again before writing. It formats only a single newly discovered partition with the expected parent, start and size. If the table changes or discovery fails, refresh the drive list and inspect it before retrying. A newly created partition may still need formatting.

Deleting a partition requires a matching drive, partition number, extent and partition identifier. A busy drive, active swap, mounted volume or active device mapping blocks partition table changes. Only the explicit whole-drive erase actions create an empty GPT or MBR table.

Unmount volumes and turn off any active swap on the selected disk before starting an installation or offline disk operation. Recovery leaves active mounts and swap alone. The First Aid check reads an unmounted filesystem. Btrfs checks run in read-only mode.

The bootloader for the requested firmware must install successfully. A clean x86 GPT install can also set up the other firmware path. UEFI installation alongside another system and UEFI repair leave BIOS boot code alone. When firmware registration fails, GRUB only uses the removable path if the fallback filename is free. The installer checks for a nonempty EFI loader for the machine architecture. Boot the disk on the target machine to verify firmware behavior.

On success or failure, the installer releases its target mounts in reverse order. If a mount was replaced or is busy, inspect the reported location before retrying. The installer leaves unrelated mounts alone.

For unattended clean installs across multiple computers, see [Managed installations](../docs/managed-install.md). A reusable profile sets the locale, keyboard, Wi-Fi, driverless printers, SMB and NFS mounts, browser associations and desktop preferences. Each computer gets a separate administrator password.

## Native Rust client review

In a Linux guest, use `vm/native-review.sh build/native-review release`.
Use `debug` as the second argument on slower builders. The script builds
the locked Rust compositor, MCP tool and two native clients. GNU tar
normalizes the archive metadata. Rebuilding twice from the same binaries
should give identical checksums. Debug archives omit debug symbols.
The archive is local review material and contains no installer or kernel.

Extract the archive into a new directory and follow its README as an
unprivileged user. The Wayland test creates a private runtime and login
marker for a software compositor. Python 3, xkbcli and the Wayland and XKB
runtime libraries are required. The visual region checks also need Pillow.
The separate clipboard check runs under headless Sway. All captures use
temporary home directories and leave the installed desktop untouched.
For loader-only images see `vm/uefi-review.sh` and `vm/check-uefi-review.py`.
