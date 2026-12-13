# First-Party Package Repository (`[finnos]`)

FinnOS defines a signed first-party pacman repository (`[finnos]`) ahead of upstream `[core]` and `[extra]` in `base/pacman.conf` with `SigLevel = Required` and mirrorlist template `repo/finnos-mirrorlist` (`https://repo.finnos.org/$repo/os/$arch`).

For A/B OS image updates delivered alongside pacman packages, see [OTA updates](ota.md).

---

## 1. Current Hosting Status

`https://repo.finnos.org/$repo/os/$arch` is a **placeholder URL** until public release hosting is provisioned:
- `base/setup.sh`, `vm/finn-install.sh`, and `vm/finn-chroot.sh` install `/etc/pacman.d/finnos-mirrorlist` and automatically fall back cleanly when `repo.finnos.org` is offline or unprovisioned.
- `base/pkgbuilds/finnos-keyring` packages the keyring (`finnos.gpg`, `finnos-trusted`, `finnos-revoked`) and mirrorlist; its shipped key material is a placeholder until production signing keys are generated outside the repo.

---

## 2. Key Custody & Publishing (`repo/`)

All repository signing keys must live **outside** the git repository (`repo/gen-signing-key.sh` refuses any `--key-dir` inside the tree):

```sh
# Generate an offline repository signing key outside the repo
repo/gen-signing-key.sh --key-dir /secure/path/finnos-repo-keys

# Sign packages, update the repo database (repo-add --verify --sign), and sync
repo/publish.sh --arch x86_64 --gpg-key <KEY_ID> --repo-dir /srv/repo \
    --rsync deploy@repo.finnos.org:/srv/repo/ path/to/*.pkg.tar.zst
```

Pass `--dry-run` to either script to validate paths and commands without mutating keys or remotes. See [repo/README.md](../repo/README.md) for script flags and `finnos-keyring` rebuild steps.
