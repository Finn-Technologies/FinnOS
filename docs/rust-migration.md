# Rust migration and verification

The integration base is FinnOS main `2be9c33`. Keep shipping binaries and registry entries in place until the corresponding runtime passes feature and visual tests. Branch work stays local pending component review.

## Session

- [x] Run all 14 Rust session tests on macOS, including kernel peer identity, rejected UIDs, socket ownership, framing, registry and launch validation. Use `cargo test --locked --manifest-path rust/Cargo.toml -p finn-session-client`. The host broker uses getpeereid. Linux retains SO_PEERCRED.
- [ ] Repeat on Linux for both target architectures. Compare the registry, Store, Android and file-open behavior with the installed broker before switching services.

## Recovery

- [x] Reject live and nested mapped system volumes, read-only and busy media, unsafe repair targets, inappropriate ESP reuse and A/B shrinking in the Rust planning paths covered by the tests. Validate inclusive free-region bounds and overflow. Disk operations remain unapproved for execution.
- [x] Add 12 host regression tests to the original six. Exercise offline digest checks, firmware, capacity floors, target selection, repair and disk operation plans without invoking disk tools.
- [ ] Keep the shipping installer authoritative. The Rust planner still needs the current installer argument contract, disk identity revalidation, owner-signed media rules and filesystem-aware resize procedures. A successful plan alone does not establish that it is safe to execute.

- [x] Validate requested extents against aligned unallocated space, convert sector offsets to bytes and reject overlapping or stale deletion targets. Partition creation plans specify inclusive byte bounds.

## Printing

- [x] Test CUPS option discovery, default selection arguments, page range validation, title, copies, paper, colour, duplex, orientation and scaling in `finn-printing`. Seven tests pass without submitting a job.
- [ ] Verify printer discovery, defaults and submissions on real queues. Port the print sheet, PDF preview, page imposition and export before retiring the existing pipeline.

## Native clients

- [x] Build independent Settings and Calculator executables with shared Fixel Display shaping, vector assets, generated colour pairs, hit targets, window buttons, focus traversal and live theme polling. From `rust/` run `cargo run --locked -p finn-settings-native` or `cargo run --locked -p finn-calculator-native` on Wayland.
- [x] Test About at 800×500 logical pixels and scales 1, 1.25 and 2, compact search at 360×480, dark window buttons, hardware parsing and calculator input. The Settings option `--snapshot PATH [--dark]` writes an isolated client render for diagnostics.
- [ ] About and Sound are native. Six sidebar destinations and the full Sound button request the existing Settings through the user broker with one `--page=KEY` argument. Test this handoff in an authenticated session. Keep the existing app registered. Additional pages, translation, assistive technology, font fallback and content scrolling remain open.
- [ ] The CPU surface presents opaque XRGB. The translucent layers in offscreen renders still need compositor backdrop integration, shadows and presentation-timed transitions. Dark and compact variants extend the light reference. Calculator uses the existing expression parser. Verify history, keyboard and scientific parity before switching the registry.


### Sound

- [x] Query the default output with wpctl, expose mute and 5% volume steps, cap increases at 100%, and read back the actual level. An unavailable output retains Refresh but exposes no mutating targets. The five system sound rows in frame 71:54 are unavailable until an interface sound service and sound set ship. No preference writes are made by these rows.
- [ ] Verify device switching, hotplug, physical output levels and the full Settings handoff. The current native client reads levels on entry, after its own changes and on explicit refresh.

### Keyboard and history

- [x] Support Ctrl+F in Settings, Ctrl+H and Ctrl+S in Calculator and Page Up / Page Down to reach all 50 history entries. Focus follows live targets. Modifier combinations no longer append text by accident.
- [ ] Port clipboard integration and check input method support.

## Firmware verification

- [x] Run `vm/uefi-review.sh` to build two 16 MiB FAT images using Clang, the repository COFF converter and mtools. Run `python3 vm/check-uefi-review.py` with QEMU and EDK2 installed. Set `QEMU_SHARE` for firmware outside the default Apple Silicon package prefix. Compare independent builds with `shasum -a 256 build/rust-review/*.img`.
- [x] Both architectures reached the existing EFI verification payload with the expected loader identity and selected entry. These images only exercise bootloader handoff. They contain no desktop, installer or OS kernel.
- [ ] Repeat the entire USB installer, first boot and recovery sequence with packaged FinnOS media on both targets.
