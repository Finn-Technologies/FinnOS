# Component repositories

FinnOS builds the integrated source in this checkout, including on offline image builders.
[components.lock](../components.lock) records the published snapshots under Finn-Technologies.
Changes in a component repository must be reviewed and brought back here before the next export.
There is no automatic synchronization.

| Repository | Scope | Check |
| --- | --- | --- |
| [FinnOS SDK](https://github.com/Finn-Technologies/FinnOS-SDK) | Rust controls, Figma assets, tokens and session client | `cargo run --locked -p finn-ui --example hello` |
| [Finn-System-UI](https://github.com/Finn-Technologies/Finn-System-UI) | Rust desktop and apps pinned to FinnOS SDK, plus Qt shell sources | `cargo test --workspace --locked` |
| [Finn-Hardware](https://github.com/Finn-Technologies/Finn-Hardware) | Guest helpers, Apple profiles, services and image recipes | `make test` |

## Desktop

The [Qt launcher](rust-preview/qt-launcher.jpg) replaces the desktop folder and recent-app
popover with a full-screen searchable grid. Open Home, type an installed app name and
press Enter. Empty results appear centered in the grid. Escape dismisses the menu. Right-click a tile for pinning options.
The [Rust launcher](rust-preview/apps.jpg) shares the icon assets. In a development guest, the Rust shell runs as a transparent Wayland overlay with a dock, app search and window switcher. See the [preview guide](../rust/README.md) for limitations.

## Export a snapshot

From the repository root, choose a fresh destination. The script copies tracked files
from the working tree, including local edits. Check the diff first. The Rust exports
run Cargo to resolve the workspace lockfile and check the build. System UI needs
the published SDK commit to be accessible to Git.

```sh
out=$(mktemp -d)
python3 scripts/export-components.py FinnOS-SDK "$out/FinnOS-SDK"
python3 scripts/export-components.py Finn-Hardware "$out/Finn-Hardware"
python3 scripts/export-components.py Finn-System-UI "$out/Finn-System-UI" \
    --sdk-rev "$(awk '$1 == "FinnOS-SDK" { print $2 }' components.lock)"
```

Compare each export against its component checkout before committing there.
After publishing SDK changes, use the new commit when exporting System UI.
Record the verified commits in components.lock. Exporting alone never pushes changes.
