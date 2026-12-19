# Repository Architecture

FinnOS builds the integrated source directly in this checkout, including on offline image builders.
Every core component and all 12 system applications are also exported as standalone public repositories under **[Finn-Technologies](https://github.com/Finn-Technologies)**.
[components.lock](../components.lock) pins the exact published 40-character commit SHA for all 15 downstream repositories.
Changes made in a component or app repository must be reviewed and brought back here before the next export — there is no automatic synchronization.

```mermaid
flowchart TD
    SDK["FinnOS-SDK<br/>(finn-ui, finn-session-client, finn-system, finn-recovery)"]
    HW["Finn-Hardware<br/>(profiles, helpers, hardware.rs)"]
    UI["Finn-System-UI<br/>(finn-shell-rs, finn-desktop-rs, finn-settings-rs, Qt shell)"]
    APPS["12 Standalone System Apps<br/>(Finn-Settings, Finn-Files, Finn-Terminal, ...)"]
    OS["FinnOS (Monorepo)<br/>Integrates all sources & pins components.lock"]

    SDK --> UI
    SDK --> APPS
    HW --> OS
    UI --> OS
    APPS --> OS
    SDK --> OS
```

## All 16 Repositories

### Integration & Core Components (4)

| Repository | Scope | Check |
| --- | --- | --- |
| [FinnOS](https://github.com/Finn-Technologies/FinnOS) | Monorepo integrating compositor, session, bootloader, ISO builder, compat runtimes, docs, and `components.lock` | `make lint && cargo test --manifest-path rust/Cargo.toml --workspace` |
| [FinnOS-SDK](https://github.com/Finn-Technologies/FinnOS-SDK) | `rust/ui`, `rust/session`, `rust/system`, `rust/recovery`, `ui/_tokens.fui`, `src/common/paths.hpp`, registry & app icons | `cargo check --workspace` |
| [Finn-Hardware](https://github.com/Finn-Technologies/Finn-Hardware) | Apple Silicon & Intel MacBook profiles, guest helpers, systemd units, image recipes, `rust/system/src/hardware.rs` | `make test` |
| [Finn-System-UI](https://github.com/Finn-Technologies/Finn-System-UI) | `finn-shell-rs`, `finn-desktop-rs`, `finn-settings-rs`, Qt shell sources (`src/shell`), shell SVG icons, wallpaper assets | `cargo check --workspace` |

### Standalone System Applications (12)

Each app repository contains a standalone Cargo workspace (`rust/apps/<id>`) whose `finn-ui`, `finn-session-client`, `finn-system`, and `finn-recovery` dependencies are pinned to the exact `FinnOS-SDK` commit SHA in `components.lock`.

| Repository | Crate / Source Path | SDK Dependencies | Check |
| --- | --- | --- | --- |
| [Finn-Settings](https://github.com/Finn-Technologies/Finn-Settings) | `rust/apps/settings` | `finn-ui`, `finn-session-client`, `finn-system` | `cargo check --workspace` |
| [Finn-Files](https://github.com/Finn-Technologies/Finn-Files) | `rust/apps/files` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Terminal](https://github.com/Finn-Technologies/Finn-Terminal) | `rust/apps/terminal` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-DeepSystem](https://github.com/Finn-Technologies/Finn-DeepSystem) | `rust/apps/deepsystem` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Notes](https://github.com/Finn-Technologies/Finn-Notes) | `rust/apps/notes` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Store](https://github.com/Finn-Technologies/Finn-Store) | `rust/apps/store` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Viewer](https://github.com/Finn-Technologies/Finn-Viewer) | `rust/apps/viewer` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Monitor](https://github.com/Finn-Technologies/Finn-Monitor) | `rust/apps/monitor` | `finn-ui`, `finn-session-client`, `finn-system` | `cargo check --workspace` |
| [Finn-Calculator](https://github.com/Finn-Technologies/Finn-Calculator) | `rust/apps/calculator` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Archive](https://github.com/Finn-Technologies/Finn-Archive) | `rust/apps/archive` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Capture](https://github.com/Finn-Technologies/Finn-Capture) | `rust/apps/capture` | `finn-ui`, `finn-session-client` | `cargo check --workspace` |
| [Finn-Flourish](https://github.com/Finn-Technologies/Finn-Flourish) | `rust/apps/flourish` | `finn-ui`, `finn-session-client` (optional `browser` feature for WebKitGTK 4.1) | `cargo check --workspace` |

## How `components.lock` Links Everything

`components.lock` stores one `<RepoName> <40-char-sha>` line per exported repository:

- `FinnOS-SDK` is exported and pushed first.
- `Finn-System-UI` and all 12 `Finn-<App>` repositories are exported with `--sdk-rev <SDK_REV>`, which rewrites internal path dependencies to `{ git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<SDK_REV>" }`, updates `Cargo.lock`, and verifies `cargo check --workspace`.
- `Finn-Hardware` is exported independently and verified with `make test`.
- `FinnOS` commits all 15 exact commit hashes in `components.lock`.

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
for repo in Finn-Settings Finn-Files Finn-Terminal Finn-DeepSystem Finn-Notes \
            Finn-Store Finn-Viewer Finn-Monitor Finn-Calculator Finn-Archive \
            Finn-Capture Finn-Flourish; do
    python3 scripts/export-components.py "$repo" "$out/$repo" --sdk-rev "$sdk_rev"
done
```

For existing repositories (`FinnOS-SDK`, `Finn-System-UI`, `Finn-Hardware`), clone them first and sync the exported files over the checkout while preserving `.git/` so repository history is preserved cleanly. Exporting alone never pushes changes.
