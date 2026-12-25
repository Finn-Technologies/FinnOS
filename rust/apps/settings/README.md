# Settings (`finn-settings`)

Standalone FinnOS Settings application built on `finn-ui` (`GlassWindow`, `GlassSidebar`, `GlassHeroCard`, `GlassCard`, `GlassRowGroup`, `GlassSwitch`, `GlassSlider`, `WindowControlsPill`), `finn-system`, and `finn-session-client`.

## Pages
- **About**: FinnOS hero gradient card (`/etc/os-release`) and 2x2 hardware grid (RAM, Storage, CPU, GPU) read live from `/proc`, `statvfs`, `lsblk`, and `/sys/class/drm`.
- **Sound**: Output volume slider wired to `wpctl` (`@DEFAULT_AUDIO_SINK@`), mute toggle, alert sound availability, and persisted startup/UI/volume feedback preferences in `~/.config/finn/settings`.
- **Appearance**: Live Light/Dark switcher, accent color swatches, Reduced Motion toggle, and wallpaper selector writing `~/.config/finn/settings` atomically.
- **Display**: Live DRM/EDID connector and mode probing via `finn-system` plus backlight slider when hardware exposes `/sys/class/backlight`.
- **Wi-Fi, Bluetooth, Network, General**: Live system telemetry and CLI inspection via `nmcli`, `bluetoothctl`, `hostnamectl`, `/sys/class/net`, `/proc`, and `/sys/class/power_supply`. Missing devices or services are reported honestly.

## Build & Test
```sh
cargo test -p finn-settings
cargo build --release -p finn-settings
```

## Native client review

The separate Wayland client under `rust/native-settings` pins the published
FinnOS-SDK revision in Cargo. No sibling checkout is required. Run
`cargo test --locked --manifest-path rust/native-settings/Cargo.toml` or
`cargo run --locked --manifest-path rust/native-settings/Cargo.toml`.
The existing workspace and its published SDK pin are unchanged.
This preview still needs desktop integration, accessibility and localization verification.

Native Sound uses five 32-pixel interface sound rows. The unavailable rows
do not modify preferences. The separate output section uses the live
default sink when accessible.

Native Appearance supports light and dark schemes, standard and reduced
motion and four accent swatches. It saves changes to the signed-in user's
settings and shows errors in the window. Wallpaper selection remains in
full Settings.

Native Network shows link states and addresses from `ip -brief address show`
with paging and manual refresh. Use full Settings for configuration. The
other four sidebar destinations use the session broker.
