# Contributing to FinnOS

Welcome to FinnOS. This guide summarizes the workflow for human contributors. AI coding agents should read [AGENTS.md](AGENTS.md) instead.

---

## Before You Change Code

1. Check [NAMING.md](NAMING.md) for product, app, binary, and library naming rules.
2. Read the relevant subsystem page in [docs/README.md](docs/README.md) — especially [docs/architecture.md](docs/architecture.md) for architectural invariants and the list of unimplemented features.
3. Keep comments focused on *why* a decision exists, never *what* the code literally does.
4. Keep documentation in sync with code changes in the same commit.

---

## Development Loop

- **On native FinnOS:** build with `make`, install with `sudo make install`, and verify live UI with `/usr/local/bin/finn-mcp` or on screen.
- **On Apple Silicon macOS:** run `vm/dev.sh` to start the Lima VM, deploy the current tree, and keep it updated as files change. On other hosts, deploy to a FinnOS dev VM via `vm/deploy.sh`. Verify via `finn-mcp` over SSH or `vm/shot.sh`. See [docs/mcp-and-vm.md](docs/mcp-and-vm.md).

Always run the static checks before opening a pull request:

```sh
make lint        # Diff hygiene, token sync, no app IDs in src/comp, branding check
make test        # Host Python suite
make test-unit   # C++20 ASan/UBSan unit tests
```

If you modify `ui/_tokens.fui`, regenerate `src/ui/generated_tokens.hpp` with:
```sh
python3 tools/tokens.py ui/_tokens.fui src/ui/generated_tokens.hpp
```

If you modify systemd units in `base/`, keep `base/` and `base/airootfs/etc/systemd/system/` identical and verify with `base/mkfinniso --check`.

---

## Pull Request & Commit Hygiene

- **One logical change per commit.** Explain *why* in the commit body.
- **Never commit build output or ad-hoc captures.** Only intentional documentation screenshots belong in `docs/images/`.
- **Update [CHANGELOG.md](CHANGELOG.md)** when user-visible behavior changes.
- **Be honest about verification.** A compositor or UI change that compiles is not proven to work until observed on a live display or via `finn-mcp`. If hardware or DRM/KMS could not be tested, state that explicitly.
