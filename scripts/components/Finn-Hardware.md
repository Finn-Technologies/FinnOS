# FinnOS Hardware Support

Hardware profiles, Apple Silicon / Intel MacBook helpers, systemd units, guest tools, image recipes, and the Rust hardware detection module (`rust/system/src/hardware.rs`) for [FinnOS](https://github.com/Finn-Technologies/FinnOS).

## Included Sources

- **Apple Silicon & MacBook**: `base/apple-silicon`, `base/finn-apple*`, `base/finn-macbook*`, `base/packages.apple-silicon`, `base/pkgbuilds/apple-t2-audio-config`
- **Tools & Guest Helpers**: `tools/finn-apple*`, `tools/finn-macbook*`, `tools/finn-t2*`, `tools/finn-j713*`, `tools/finn-touch-id*`, `tools/finn-guest-tools`
- **Profiles & Rust Hardware Module**: `src/system/apple_silicon_profile.hpp`, `src/system/macbook_profile.hpp`, `src/system/guest_tools.*`, `rust/system/src/hardware.rs`
- **Documentation & Tests**: `docs/apple*`, `docs/hardware.md`, `docs/macbook-support.md`, `tests/unit/test_apple_silicon_profile.cpp`, `tests/unit/test_macbook_profile.cpp`

## Check

Run `make test` with a C++20 compiler to verify the Apple Silicon and Intel MacBook profile classifiers. This does not exercise physical devices. Full services, guest helpers, and image recipes are integrated and installed through [FinnOS](https://github.com/Finn-Technologies/FinnOS).
