# First-Party Pacman Repository Tooling (`repo/`)

Scripts and templates for managing the signed `[finnos]` pacman repository (`SigLevel = Required`). See [docs/repo.md](../docs/repo.md) for architecture and hosting status.

---

## Files

- **`finnos-mirrorlist`** — installed to `/etc/pacman.d/finnos-mirrorlist` by `finnos-keyring` and the installers (`https://repo.finnos.org/$repo/os/$arch`).
- **`gen-signing-key.sh`** — generates an offline GPG signing key. Refuses any `--key-dir` inside the git repository. Supports `--dry-run`.
- **`publish.sh`** — signs packages, runs `repo-add --verify --sign`, and syncs the repository tree via `rsync -avz --delete-after --delay-updates`. Supports `--dry-run`.

---

## Usage

```sh
# 1. Create signing key outside the repository
repo/gen-signing-key.sh --key-dir /secure/path/finnos-repo-keys

# 2. Publish signed packages
repo/publish.sh \
    --arch x86_64 \
    --gpg-key <KEY_ID> \
    --repo-dir /srv/repo \
    --rsync deploy@repo.finnos.org:/srv/repo/ \
    path/to/*.pkg.tar.zst
```
