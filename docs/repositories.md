# Repository Architecture

FinnOS builds the integrated source directly in this checkout, including on offline image builders.
Every core component and all 11 system applications are also exported as standalone public repositories under **[Finn-Technologies](https://github.com/Finn-Technologies)**.
[components.lock](../components.lock) pins the exact published 40-character commit SHA for all 14 downstream repositories.
Changes made in a component or app repository must be reviewed and brought back here before the next export — there is no automatic synchronization.

```mermaid
flowchart TD
    SDK["FinnOS-SDK<br/>(finn-ui, finn-session-client, finn-system, finn-recovery)"]
    HW["Finn-Hardware<br/>(profiles, helpers, hardware.rs)"]
    UI["Finn-System-UI<br/>(finn-shell-rs, finn-desktop-rs, finn-settings-rs, Qt shell)"]
    APPS["11 Standalone System Apps<br/>(Settings, Files, Console, ...)"]
    OS["FinnOS (Monorepo)<br/>Integrates all sources & pins components.lock"]

    SDK --> UI
    SDK --> APPS
    HW --> OS
    UI --> OS
    APPS --> OS
    SDK --> OS
```

## All 15 Repositories

### Integration & Core Components (4)

| Repository | Scope | Check |
| --- | --- | --- |
| [FinnOS](https://github.com/Finn-Technologies/FinnOS) | Monorepo integrating compositor, session, bootloader, ISO builder, compat runtimes, docs, and `components.lock` | `make lint && cargo test --manifest-path rust/Cargo.toml --workspace` |
| [FinnOS-SDK](https://github.com/Finn-Technologies/FinnOS-SDK) | `rust/ui`, `rust/session`, `rust/system`, `rust/recovery`, `ui/_tokens.fui`, `src/common/paths.hpp`, registry & app icons | `cargo check --workspace` |
| [Finn-Hardware](https://github.com/Finn-Technologies/Finn-Hardware) | Apple Silicon & Intel MacBook profiles, guest helpers, systemd units, image recipes, `rust/system/src/hardware.rs` | `make test` |
| [Finn-System-UI](https://github.com/Finn-Technologies/Finn-System-UI) | `finn-shell-rs`, `finn-desktop-rs`, `finn-settings-rs`, Qt shell sources (`src/shell`), shell SVG icons, wallpaper assets | `cargo check --workspace` |

### Standalone System Applications (11)

Each app repository contains a standalone Cargo workspace (`rust/apps/<id>`) whose `finn-ui`, `finn-session-client`, `finn-system`, and `finn-recovery` dependencies are pinned to the exact `FinnOS-SDK` commit SHA in `components.lock`.

| Repository | Crate / Source Path | SDK Dependencies | Check |
| --- | --- | --- | --- |
| [Settings](https://github.com/Finn-Technologies/Settings) | `rust/apps/settings` | `finn-ui`, `finn-session-client`, `finn-system` | `cargo check --workspace` |
| [Files](https://github.com/Finn-Technologies/Files) | `rust/apps/files` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Console](https://github.com/Finn-Technologies/Console) | `rust/apps/terminal` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [DeepSystem](https://github.com/Finn-Technologies/DeepSystem) | `apps/deepsystem` | `finn-native`, `finn-session-client` | `cargo test --locked` |
| [Notes](https://github.com/Finn-Technologies/Notes) | `rust/apps/notes` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Store](https://github.com/Finn-Technologies/Store) | `rust/apps/store` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Viewer](https://github.com/Finn-Technologies/Viewer) | `rust/apps/viewer` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Monitor](https://github.com/Finn-Technologies/Monitor) | `rust/apps/monitor` | `finn-ui`, `finn-session-client`, `finn-system` | `cargo check --workspace` |
| [Calculator](https://github.com/Finn-Technologies/Calculator) | `rust/apps/calculator` | `finn-native` from a pinned SDK revision | `cargo test --locked -p finn-calculator` |
| [Archive](https://github.com/Finn-Technologies/Archive) | `rust/apps/archive` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Capture](https://github.com/Finn-Technologies/Capture) | `rust/apps/capture` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |

## How `components.lock` Links Everything

`components.lock` stores one `<RepoName> <40-char-sha>` line per exported repository:

- `FinnOS-SDK` is exported and pushed first.
- `Finn-System-UI` and all 11 app repositories are exported with `--sdk-rev <SDK_REV>`, which rewrites internal path dependencies to `{ git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<SDK_REV>" }`, updates `Cargo.lock`, and verifies `cargo check --workspace`.
- `Finn-Hardware` is exported independently and verified with `make test`.
- `FinnOS` commits all 14 exact commit hashes in `components.lock`.

### Independent native clients

The DeepSystem export builds the native client from `apps/deepsystem`. Its
workspace uses the application lockfile and snapshots the shared paths, Calculator
expression parser and Wayland presenter used by the integrated client. The
older GTK preview stays outside that export.

Settings also exports `rust/native-settings` as a separate workspace.
Calculator exports the `rust/apps/calculator` library and executable with
the `rust/native-calculator` review binary in its own workspace. Each native
workspace has a lockfile. Upstream SDK `ccb9753` supplies the GTK-free client
dependencies. The integrated checkout keeps local paths for offline builds.
The standalone GTK Settings workspace has an older independent pin.

Run `python3 tests/test_native_exports.py` from the integration checkout.
Set `FINN_TEST_EXPORT_BUILDS=1` to resolve the staged lockfiles and run
frozen tests and release builds in temporary directories without siblings.
The first dependency resolution may use the network. A shared absolute
`CARGO_TARGET_DIR` can speed repeated builds. The exporter flag
`--skip-check` only stages files and seeds each lock from the integrated
workspace. Resolve each workspace before distributing it.

## Verified ARM64 VM Footprint

Measured live inside the `FinnOS-Rust` ARM64 QEMU/KVM guest running `finn-shell-rs shell` alongside `settings`, `files`, `terminal`, and `monitor` (pure-Rust `resvg`/`image` decoding, zero `glycin`/`bwrap` subprocesses):

| Process | RSS (KB) | RSS (MB) |
| --- | ---: | ---: |
| `finn-session` | 4,736 | 4.6 |
| `finn-comp` | 246,816 | 241.0 |
| `finn-shell-rs` | 46,688 | 45.6 |
| `finn-settings` | 38,304 | 37.4 |
| `finn-files` | 36,720 | 35.9 |
| `finn-terminal` | 34,672 | 33.9 |
| `finn-monitor` | 38,400 | 37.5 |
| `glycin-svg` / `glycin-image-rs` / `bwrap` | 0 | 0 subprocesses |

After closing the test apps, idle RSS returned to `finn-session` 4.6 MB, `finn-comp` 211.4 MB, `finn-shell-rs` 45.1 MB, with **0** `glycin`/`bwrap` subprocesses. See the [Rust preview guide](../rust/README.md) for all 22 verified screenshots and limitations.

## Desktop

The [Qt launcher](rust-preview/qt-launcher.jpg) replaces the desktop folder and recent-app popover with a full-screen searchable grid.
The [Rust shell](rust-preview/desktop.jpg) and [launcher](rust-preview/apps.jpg) share the exact same icon assets (`assets/icons/apps`) and Figma tokens (`ui/_tokens.fui`).

## Exporting Snapshots

From the repository root, commit changes first (`export-components.py` reads tracked files via `git ls-files`), then export into a fresh directory:

```sh
out=$(mktemp -d)
python3 scripts/export-components.py FinnOS-SDK "$out/FinnOS-SDK"
python3 scripts/export-components.py Finn-Hardware "$out/Finn-Hardware"

# After committing and pushing FinnOS-SDK, pass its 40-char SHA:
sdk_rev="<40-char-sdk-sha>"
python3 scripts/export-components.py Finn-System-UI "$out/Finn-System-UI" --sdk-rev "$sdk_rev"
for repo in Settings Files Console DeepSystem Notes \
            Store Viewer Monitor Calculator Archive \
            Capture; do
    python3 scripts/export-components.py "$repo" "$out/$repo" --sdk-rev "$sdk_rev"
done
```

For existing repositories (`FinnOS-SDK`, `Finn-System-UI`, `Finn-Hardware`), clone them first and sync the exported files over the checkout while preserving `.git/` so repository history is preserved cleanly. Exporting alone never pushes changes.
