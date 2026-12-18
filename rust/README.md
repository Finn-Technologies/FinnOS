# FinnOS Rust preview

This opt-in workspace runs alongside the shipping desktop. It leaves boot, authentication, installation, recovery and the production application registry unchanged. The checkout still reports its actual VERSION. A preview identifier in Cargo does not mark a system release.

![Settings in the ARM64 guest](../docs/rust-preview/about.jpg)

## Build and run

From the repository root, use a recent stable Rust toolchain, pkg-config, GTK 3 development files, GdkPixbuf with SVG and JPEG support, and the bundled Fixel Display font installed for Fontconfig. Cargo needs registry access on the first build unless dependencies are cached. On minimal guests install the image loader, MIME database and icon theme required by GTK file dialogs.

```sh
make rust-test
make rust-settings
make rust-preview APP=calculator
make rust-preview APP=desktop
cargo run --manifest-path rust/Cargo.toml --locked -p finn-settings-rs -- --apps
cargo run --manifest-path rust/Cargo.toml --locked -p finn-desktop-rs --features browser -- flourish
cargo build --manifest-path rust/Cargo.toml --locked --release --workspace
cargo test --manifest-path rust/Cargo.toml --locked --workspace --all-features
```

The optional browser feature requires WebKitGTK 4.1. The default release build excludes it. The default workspace members for plain Cargo commands are the [boot inspector](boot/README.md), [scene library](comp/README.md) and [session client](session/README.md). These build without GTK. The release binaries share the system GTK libraries. The ISO, installer and VM source archives exclude Cargo build output.

## Desktop and system screens

The [design file](https://www.figma.com/design/mcYHWcWRQEKwbXC7H6wFhb/FinnOS---Abhi?node-id=20-63) includes Settings, desktop, lock, boot, setup and icon references. The implementation uses the original image with the rotation and crop from desktop frame 2:285. Registry app artwork lives in assets/icons/apps at the repository root. Qt and Rust use the same SVG files. The Rust SDK also bundles interface symbols from ui/icons and ui/assets. The SDK reads the shared palette and motion tokens at build time. Running clients reload dark appearance, accent and reduced motion preferences. The full-screen launcher follows Apps - New (144:169). Other New frames remain excluded. The desktop wallpaper source is desktop/wallpaper.jpg. The separate Apps image fill in desktop/apps-background.jpg is cropped, rotated and blurred at build time. The gradient and glyph layers remain separate widgets.

Use the following IDs with the rust-preview target. In shell mode Escape dismisses the launcher.

### Rust shell in a development VM

In a disposable signed-in guest running finn-comp and finn-session, run
`make rust-preview APP=shell` as the session user with the normal shell absent.
Use a writable compositor state directory and a registry pointing to the staged
apps. Leave the production shell service intact on real systems. The preview
does not implement session locking, authentication or idle protection.

The compositor supplies the desktop background. For the Figma crop, set the
guest user's wallpaper to the desktop.png generated in the desktop crate's
Cargo build output. The shell publishes the four dock blur rectangles and
limits its pointer region to the dock until Home opens. Click the clock for
a calendar or the stacked windows glyph to focus a window. The launcher
keeps cached tiles while refreshing the installed catalogue. Filtering checks
installed names and IDs. The guest account, local time, app list and device
availability are live. Notes and Calculator occupy the last two dock slots
because the reference Calendar and Messages apps are absent from this registry.

| ID | Scope |
| --- | --- |
| [shell](../docs/rust-preview/desktop.jpg) | Transparent full-screen Rust overlay with [launcher](../docs/rust-preview/apps.jpg), task switcher, [calendar](../docs/rust-preview/calendar.jpg) and [device readings](../docs/rust-preview/devices.jpg). |
| desktop | Standalone maximized wallpaper and dock demo. The compositor reserves a strip at the bottom. |
| wallpaper | Displays the configured background and follows changes. An unset image uses the Figma wallpaper. Missing configured files report an error. |
| [boot-preview](../docs/rust-preview/boot-preview.jpg) | Timed animation for visual review. The progress bar is independent of firmware and system startup. |
| [lock-preview](../docs/rust-preview/lock-preview.jpg) | Clock, user and visual layout only. It cannot secure a session or accept credentials. |
| [setup-preview](../docs/rust-preview/setup-preview.jpg) | Navigate between welcome, [language](../docs/rust-preview/language.jpg), [country](../docs/rust-preview/country.jpg) and appearance choices. Changes stay in this preview. The model referenced in the design note is absent. |
| [recovery](../docs/rust-preview/recovery.jpg) | Read-only drive diagnostics with lsblk and checksum comparison with sha512sum. No partition editing, repair or installation. |

## Application coverage

Settings has its own binary. Other rows use the application ID as the first argument of finn-desktop-rs. The file-based tools accept a path where implemented.

| Application | Implemented behavior and limits |
| --- | --- |
| [Settings](../docs/rust-preview/about.jpg) | About, sidebar search, [dark appearance](../docs/rust-preview/dark.jpg), reduced motion, display and device queries, [Sound](../docs/rust-preview/sound.jpg) output level and mute through wpctl. Interface sounds remain unavailable. Bluetooth, network, Wi-Fi and display pages are informational. |
| [calculator](../docs/rust-preview/calculator.jpg) | Arithmetic and scientific expressions, radians and input validation. |
| [notes](../docs/rust-preview/notes.jpg) | Plain text editor with guarded creation, version-checked saves and unsaved change prompts. |
| [files](../docs/rust-preview/files.jpg) | Local navigation, open, create folder, rename and duplicate. |
| [viewer](../docs/rust-preview/viewer.jpg) | GdkPixbuf image loading, fit and zoom. PDF support remains in the shipping app. |
| [terminal](../docs/rust-preview/terminal.jpg) | VTE 2.91 for GTK 3, real shell and clipboard controls. |
| [monitor](../docs/rust-preview/monitor.jpg) | CPU, memory and process readings from procfs, with process filtering. |
| [archive](../docs/rust-preview/archive.jpg) | ZIP and tar listings, tar.gz creation with overwrite protection. No extraction. |
| [capture](../docs/rust-preview/capture.jpg) | Delayed compositor capture, PNG save, clipboard and open. Needs the existing compositor capture IPC. |
| [store](../docs/rust-preview/store.jpg) | Catalogue search, broker launch and confirmed per-user Flatpak installation. No configured remote was available to test installation. |
| [deepsystem](../docs/rust-preview/deepsystem.jpg) | One user-submitted prompt to an explicitly selected local HTTP port on 127.0.0.1 using curl. No model downloads or automatic inference. No provider, agent or model management UI. |
| [flourish](../docs/rust-preview/flourish.jpg) | Optional WebKit browser with URL validation, navigation and reload. Downloads and extensions remain in the shipping browser. |

## Verification and release limits

The linked JPEGs are finn-mcp captures from an ARM64 QEMU/KVM snapshot with virtio GPU, direct kernel boot, custom init, the existing compositor and a signed-in test user. Captures span multiple development builds. A temporary guest registry pointed at the Rust binaries. Generate an equivalent catalogue with `python3 rust/preview-registry.py /run` if binaries are staged under /run. The script prints the catalogue only. Installation records are separate and must reflect actual executables. Add --browser only for a browser-enabled build.

The guest needed temporary GTK loaders, MIME data, icons, VTE, WebKit and a Fontconfig directory for the bundled font. The Rust desktop launched Settings and Calculator through the existing broker. Pointer and keyboard input evaluated (42+6)/3 to 16. The appearance switch updated the desktop and Settings, Capture saved a PNG, and setup navigation moved from welcome through language to country. The guest reported missing D-Bus machine ID and IBus warnings. It had no usable audio sink. Browser navigation, live inference, full app workflows, scaling and physical devices were not verified.

The shell was checked at the reference size of 1280 × 832. Earlier preview captures used 1280 × 800. The file has no standalone window designs for the other eleven registry apps. They share GTK controls and the Settings window style. Exact visual parity, full session management, full accessibility, localization, complete app parity and production integration remain outstanding. The Rust boot inspector and scene policy have host tests only. The existing firmware loader, compositor, greeter, security boundary and installer remain authoritative.
