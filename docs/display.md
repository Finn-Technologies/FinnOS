# Display resolution and refresh rate

In Settings, open Display and choose a resolution supported by the monitor.
The highlighted resolution describes the running desktop. A separate message
shows a pending change. Save your work and restart FinnOS to use it.
Selecting the current resolution and rate again replaces the pending choice.
Scale changes still take effect immediately.

To inspect modes or save one from a signed-in desktop terminal, run
`finn-display --list` and then, for example, `finn-display --set 1920x1200`.
A reported rate can be selected with `--set 1920x1200@60`. Omitting the rate
lets Qt choose it. The tool currently selects a single connected output.
Unreported custom timings require separate administrator authorization.

The mode list starts with sizes reported by DRM. FinnOS reads preferred
timings and refresh rates from EDID blocks with valid checksums. A bad
extension cannot add a rate. If the base block is damaged, the kernel's
mode list remains available and the rate can be left on automatic.

## How a mode is saved

The installer and base setup provide a sudoers rule for the `finn` group
that permits only `/usr/local/bin/finn-display --commit-reported`. The
helper checks the caller against the root-owned desktop login record and
rejects pending logouts. Its input is one bounded line with a resolution
and optional rate. It probes DRM again, derives the GPU and connector,
and atomically replaces `/etc/finn/kms.json`. The request cannot supply
a path, command, JSON document or custom timing. Other connectors and
existing KMS settings are preserved. The user's settings file also records
the requested mode. The system KMS file controls startup.

Install the helper, Settings, compositor and rule together. Older installations
that lack the rule need the matching system update. Keep the sudoers file
owned by root with mode `0440` and verify it with `visudo -cf /etc/sudoers.d/finn-display`.
The runtime also ships an inactive template at
`/usr/local/share/finn/finn-display.sudoers`. The [A/B updater](ota.md)
uses it when migrating older installations. A local override takes precedence.

The compositor gives Qt a private copy of the saved file at startup. A
live change to the file watched by EGLFS can resize Qt's logical screen
even when the kernel retains the old framebuffer. Disconnecting clients
to restart the compositor would close open applications.

## Verification

Use a disposable ARM64 guest with a virtio GPU. Test both a first save
and a subsequent change when a configuration already exists.

1. Start at 1280 × 800 and check that the GPU lists 1920 × 1200.
2. Keep an application open, save 1920 × 1200 in Settings and check the
   restart notice. The active desktop, screenshot dimensions and kernel
   scanout should all remain 1280 × 800. Check the entire screen for
   cropping and blank regions.
3. Restart from the installed disk. Verify 1920 × 1200 at the greeter and
   in the signed-in session. Compare the output reported by `finn-mcp`
   with a hypervisor screenshot and the DRM CRTC state where available.
4. Switch back and repeat. Test another account and an unsupported mode.
   A rejected request must leave the saved configuration intact.

Run `tests/unit/test_display_modes` for parsing and mode selection. On Linux
with the helper built, `python3 tests/test_display_helper.py` also checks
authorization and writes inside private user and mount namespaces. It skips
that portion when the host lacks the required namespace support or paths.
