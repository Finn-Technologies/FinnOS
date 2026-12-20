# Managed installations

A lab can reuse one offline FinnOS image and one UTF-8 profile. Give each PC its own hostname, disk selection and administrator password. After setup the greeter asks for a login. The local administrator is `finn`. Give students separate standard accounts.

## Prepare a profile

Keep the profile and password files on private storage outside the source tree and OS image. Both must be regular files owned by the user running the installer, normally root, with permissions `0600` or `0400`. Keep the password file separate for each machine. Use a single line of 12–256 UTF-8 bytes without a colon. The installer reads a private snapshot, passes the password through standard input and removes the temporary files on exit.

The following example uses fictional network names and credentials. Replace them before use. Only `[desktop]` is required. Omit sections for services the site does not use. Values occupy one line. Leading and trailing spaces are trimmed.

```ini
[desktop]
locale=de_DE.UTF-8
keyboard=de
browser=flourish.desktop

[settings]
dark=0
high_contrast=0
reduced_motion=1
screen_reader=0
screen_zoom_enabled=0
tap_to_click=1
accent=#25599A
text_scale=1.1

[wifi]
ssid=Newsroom
psk=replace-with-site-passphrase

[printers]
Editorial=ipps://print.example.edu/ipp/print

[smb Layout]
server=files.example.edu
path=Layout
access=rw
username=site-layout
password=replace-with-site-credential

[nfs Photos]
server=files.example.edu
path=exports/photos
access=ro
```

- The supported locales are `de_DE.UTF-8`, `de_AT.UTF-8`, `de_CH.UTF-8`, `en_GB.UTF-8`, `en_US.UTF-8` and `tr_TR.UTF-8`. Choose `de`, `ch`, `gb`, `us` or `tr` for the keyboard. Use an installed desktop entry that handles HTTPS. The installer sets the XDG defaults for HTTP, HTTPS, HTML and XHTML and keeps other file associations.
- Boolean settings accept `0` or `1`. Text scale ranges from 0.75 to 2.5. The accent uses six hexadecimal digits.
- The initial administrator and new local accounts start with the selected keyboard layout and the explicit `[settings]` values. The installer writes those public defaults to `/etc/skel/.config/finn/settings`. It rejects conflicting files and symbolic links during preflight. Single-account creation and class-list imports keep these defaults when assigning the avatar. Students can change their own preferences. Existing homes and homes created by directory services do not receive this template.
- Set `screen_reader=1` to start [Orca at login](screen-reader.md). Include `orca`, `at-spi2-core`, `speech-dispatcher`, `espeak-ng` and their dependencies in the installed image or the signed offline bundle.
- Wi-Fi uses WPA Personal. The connection is system-wide. NetworkManager reads the root-only keyfile at boot. Enterprise authentication requires a site-specific connection.
- Give each driverless printer a unique queue name. Use an IPP or IPPS URI without credentials. At boot, the local CUPS scheduler configures unshared queues. If one printer is offline, setup continues with the others. The system retries pending queues when a network or VPN connects, a DHCP lease changes or the PC restarts. If a printer comes online without a network change, run `sudo systemctl restart finn-setup-printers.service`. Check the queue with `lpstat -v` and print a test page.
- NetworkManager queues the configured mounts in the background when a connection or VPN comes up or a DHCP lease changes. An offline file listing never initiates a mount. In Files, open **Filesystem → mnt → Layout** or **Photos**. Connected volumes appear under Locations. An unmounted directory is reserved for root so a student cannot accidentally save work there.
- Choose `ro` or `rw` for each share. Use letters, digits, underscores, dots and hyphens for path components. NFS paths are relative to the NFSv4 root. NFS uses the server's Unix identity mapping and permissions.
- SMB requires SMB 3.1.1 encryption. Use a dedicated server account for each share. Its credentials are stored under `/etc/finn/smb` with mode `0600`. By default only the local administrator `finn` and root can use the mount. Per-student SMB sign-in and server browsing are outside this profile.

## Give selected students access to a shared folder

For a common working folder, add `local_group=finn-share-news` to the corresponding SMB section before installation. Setup creates an empty local group. Use the prefix `finn-share-` followed by a lowercase letter and up to 20 more lowercase letters, digits, hyphens or underscores. A name that already exists is rejected. Reusing a name across sections in the same profile gives the group access to each of those shares.

After installation, create separate standard accounts. As an administrator, add a student on each PC where they need access. For example, to grant access to the local account `lisa`, run the following.

```sh
sudo gpasswd -a lisa finn-share-news
id lisa
```

Have the student sign out and back in, then open **Files → Filesystem → mnt → Layout**. Test that an account outside the group cannot open the folder. Use `access=ro` for a read-only folder. To remove access, run `sudo gpasswd -d lisa finn-share-news` and end the student's sessions. Existing processes keep their group membership until they exit. Remove memberships before deleting or reusing account names. Keep the group's numeric ID reserved while the mount is configured.

All members use the same server identity. Restrict it to the intended folder on the server. Use a separate identity for private work or when the server needs to record individual activity. Directory enrollment and NFS permissions are independent of the local SMB group. See [mount.cifs](https://man7.org/linux/man-pages/man8/mount.cifs.8.html) for the client permission model.

## Check the medium

From the live console, check the profile against the mounted offline filesystem. This does not partition a disk.

```sh
python3 -I /opt/finnos/vm/finn-provision.py check /run/site/newsroom.ini /run/site/desk-01.pass \
    --image /run/archiso/airootfs --source /opt/finnos
```

The generic x86_64 and ARM64 media include `cifs-utils` for SMB and `nfs-utils` for NFS. On older or custom media, check for `/usr/bin/mount.cifs` and `/usr/bin/mount.nfs` in the mounted image.

When the image lacks either, prepare a directory of signed packages and their dependencies on an up-to-date staging PC with the same architecture and package versions as the image. For example, in a matching environment with a populated package database, use `pacman -Sw --cachedir /run/site/packages cifs-utils nfs-utils`. Include the detached `.sig` files. Use a dedicated directory containing only the packages intended for every target. Add `--packages /run/site/packages` to the check and `--profile-packages /run/site/packages` to the installer. Verification uses the live system's package trust store and a temporary copy of the image's installed package database. The local transaction has no remote mirrors. If a required dependency or signature fails verification, setup stops before partitioning.

## Install each PC

**Clean installation erases the selected disk.** Back up existing data and verify the device name, size and model on each machine. Set `TARGET_DISK` to the selected whole device. Use a different password file and hostname for every PC. The profile cannot supply the disk or confirmation.

```sh
lsblk -d -o NAME,SIZE,MODEL,SERIAL
finn-install --mode clean --disk "${TARGET_DISK:?choose the verified target disk}" --yes \
    --offline-only --hostname desk-01 --timezone Europe/Berlin \
    --profile /run/site/newsroom.ini --admin-password-file /run/site/desk-01.pass
```

Use the mounted live root for package validation. Raw archive installs with no unpacked root can check the target's files only after extraction. Existing reinstall, repair and dual-boot modes reject managed setup. Without a profile the normal first-boot assistant runs.

Check for `FINN_INSTALL_COMPLETE`, then boot the installed disk, sign in and verify Wi-Fi, the printer list, browser associations and access to each share on the site network. Remove private media after use. A successful offline install establishes configuration only. It cannot verify the site's credentials or connectivity.

If the server comes back after a failed connection, an administrator can retry with `sudo systemctl start /mnt/Layout /mnt/Photos` and check `systemctl status /mnt/Layout /mnt/Photos`. Substitute the configured paths. The hook at `/etc/NetworkManager/dispatcher.d/70-finn-shares` starts only those mount units. Disconnecting an active file server can still interrupt work or make an open file wait for the network. Close files before disconnecting.

## Repeat the ARM64 installation check

On an ARM64 host with QEMU, hardware acceleration, `bsdtar` and the QEMU EDK II firmware, run the following from the checkout. Use a verified ISO. On Linux, set `FINN_ARM_FIRMWARE` to the directory containing `edk2-aarch64-code.fd` and `edk2-arm-vars.fd`. The default on Apple Silicon is `/opt/homebrew/share/qemu`.

```sh
FINN_MANAGED_ARM_ISO=/path/to/finnos-aarch64.iso python3 -B tests/test_managed_vm.py -v
```

The test creates a private sparse 26 GiB disk, copies the firmware variables, disables networking and attaches the ISO read-only. It generates temporary credentials, checks the live image, installs the German profile and inspects the result before booting from the disk alone. It signs in on the serial console, creates one standard account, imports another and checks their keyboard, accessibility, avatar and file permissions. The test deletes the disk on exit. Reserve at least 8 GiB of free space for temporary files. Physical devices, graphical sign-in, printing and connections to real servers need separate checks.
