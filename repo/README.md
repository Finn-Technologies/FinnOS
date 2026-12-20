# FinnOS package publishing

The [package repository guide](../docs/repo.md) covers the [public channel](https://github.com/Finn-Technologies/FinnOS-Packages), trust setup, signing and mirroring.

- `finnos-mirrorlist` is the image template for the reserved host.
- `gen-signing-key.sh` generates a protected signing key outside the source tree. It exports the newly generated fingerprint and refuses to overwrite existing public material.
- `publish.sh` prepares and verifies a signed architecture directory. Use `--dry-run` to inspect the planned operations. An rsync destination must be dedicated to this repository.

Run `python3 -B tests/test_signed_repository.py` from the source root to check publisher validation. The end-to-end signing test needs the Linux repository tools.
