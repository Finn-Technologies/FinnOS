# First-party package repository

[FinnOS Packages](https://github.com/Finn-Technologies/FinnOS-Packages) publishes signed pacman packages for x86_64 and aarch64. It is opt-in. A/B system images have their own [OTA release process](ota.md) and signing key.

## Configure a workstation

Fresh offline installations create a local package keyring on each PC and populate it from the public keys shipped with the system. The temporary keyring on the installer stays on the installer. Enabling FinnOS Packages still requires an administrator to verify and trust the channel certificate.

On a fresh offline x86_64 installation, an unmodified base mirror list can contain only commented examples. In that case the installer enables up to two HTTPS entries from its worldwide section. It makes no network request. This step skips active or edited lists, reinstalls and ARM systems. It leaves the first-party channel opt-in.

Run `pacman-conf --repo core Server` and `pacman-conf --repo extra Server` before installing packages. On x86_64 also check `pacman-conf --repo multilib Server`. If a list is empty, select an approved HTTPS server for the machine's architecture in `/etc/pacman.d/mirrorlist` and repeat the checks. The signed FinnOS packages depend on these base repositories.

On older installations with a missing or empty `/etc/pacman.d/gnupg`, initialize the system keyring before adding the channel. Keep an existing keyring intact.

```sh
sudo pacman-key --gpgdir /etc/pacman.d/gnupg --init &&
    sudo pacman-key --gpgdir /etc/pacman.d/gnupg --populate
```

Confirm the signing fingerprint with your administrator before enabling a new package source. The primary fingerprint for this channel is `BEFD1EFBB48A1952F20992477B27BB360BD76CA3`. [Installation instructions](https://github.com/Finn-Technologies/FinnOS-Packages#verify-the-signing-key) cover downloading the public certificate, selecting this fingerprint and establishing local trust.

Back up `/etc/pacman.conf`. Pika Backup requires GTK 4. To use `finnos-editorial`, remove only `gtk4` from `IgnorePkg` in `[options]`. To keep the German guides, add this line after the other `NoExtract` entries in `[options]`.

```ini
NoExtract = !usr/share/doc/finnos-editorial/USAGE.md !usr/share/doc/finnos-accessibility/USAGE.md
```

Use one active section for the repository. Preserve the base package sources. The [configuration preview](https://github.com/Finn-Technologies/FinnOS-Packages#configure-pacman) shows the proposed edits for a standard installation.

```ini
[finnos]
SigLevel = Required TrustedOnly
Server = https://raw.githubusercontent.com/Finn-Technologies/FinnOS-Packages/main/$repo/os/$arch
```

The default image template still points to `repo.finnos.org`, a reserved host. The setup scripts disable that section when it is unreachable. The optional channel above works independently. The empty keyring in `base/pkgbuilds/finnos-keyring` belongs to the reserved host. The public channel provides a separate `finnos-packages-keyring` package.

After configuring trust, install the desired packages with a full system update. Review the transaction first.

```sh
sudo pacman -Syu --needed finnos-editorial finnos-accessibility
```

- `finnos-editorial` selects Pika Backup, GNOME Keyring, KeePassXC, Xwayland, SMB and NFS clients. The [managed install profile](managed-install.md) configures site shares. Open **Pika Backup** to choose a destination. Use a separate drive for recovery from disk failure. Keep the encryption password accessible away from that drive. The desktop keyring can need a separate unlock after sign-in.
- `finnos-accessibility` installs the **Screen Reader** launcher, Orca, Speech Dispatcher and eSpeak NG. Use `orca --setup` for preferences. Speech depends on each application's accessible labels and focus events.
- The packages include German instructions under `/usr/share/doc/finnos-editorial` and `/usr/share/doc/finnos-accessibility`. Their dependencies come from the workstation's configured repositories. The full set needs network access or a prepared offline package cache.

## Publish a signed repository

Use a dedicated signing home outside both source and publication trees. For a new channel, create a protected key with `repo/gen-signing-key.sh --key-dir /secure/path/finnos-repo-keys`. Back up the key and revocation certificate securely. Distribute the fingerprint independently. Use the channel's existing key for routine releases. The `--no-passphrase` switch is for disposable test keys only.

Run on Linux with GnuPG, pacman repository tools supporting `--include-sigs`, bsdtar, flock and GNU coreutils with atomic directory exchange support. Use one dedicated staging directory per channel.

```sh
repo/publish.sh --arch x86_64 \
    --gnupghome /secure/path/finnos-repo-keys/gnupg \
    --gpg-key "${FINGERPRINT:?specify the full signing fingerprint}" \
    --repo-dir /srv/repo packages/*.pkg.tar.zst
```

The publisher checks names, architecture, package metadata, existing signatures and both indexes. It signs packages, embeds their signatures, verifies the rebuilt database and file list, then swaps the staged architecture into place. An existing package filename must retain identical bytes. Increase the package release number for any change. An invalid previous signature requires recovery from a verified copy.

Repeat for aarch64. For static Git hosting, copy the generated `finnos/` tree with links dereferenced so the short database names serve actual bytes. Verify the published endpoint using a clean pacman database. The public repository includes a `verify.sh` script. For a dedicated rsync mirror, `--rsync` mirrors the entire staged repository and removes obsolete destination files. Review `--dry-run` before using it.
