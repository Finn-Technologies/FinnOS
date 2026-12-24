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
