# Display resolution and refresh rate

In Settings, open Display and choose a resolution supported by the monitor.
Settings filters sizes advertised by the connected DRM output to match
the preferred EDID aspect ratio, allowing 0.5% for pixel rounding. Without
a preferred timing, the first kernel mode supplies the reference. The active
mode remains visible in the summary even if it falls outside this list.

In a VM the virtual display supplies the aspect ratio. If the hypervisor
does not report host window changes, fullscreen retains the virtual display's
preferred shape. On UTM virtual outputs selecting a size changes the running
desktop and saves it for startup.
Physical displays still show pending changes that require a restart.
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

## Additional VirtIO resolutions

On a VirtIO PCI GPU, an administrator can also register timings tested on
that VM in `/etc/finn/verified-virtual-modes`. This optional root-owned file
must not be group or world writable. Each line names one connector and
mode, for example `card0-Virtual-1 2560x1600@60`. Verify the active DRM
scanout after a custom mode change before registering it. Only exact aspect
matches at 60 Hz up to 3840 × 2400 are accepted. The helper generates the
timings itself. These entries appear as `verified-virtual` in the CLI and
do not change physical display choices.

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

On virtual EGLFS outputs the compositor mirrors atomic configuration saves
into a stable file watched by Qt. It recreates the native output surface
when geometry changes so the GPU gets buffers of the new size. The Wayland
server and clients stay connected. Physical displays use a startup snapshot.

## Verification

Use a disposable ARM64 guest with a virtio GPU. Test both a first save
and a subsequent change when a configuration already exists.

1. Start at 1280 × 800 and check that the GPU lists 1920 × 1200.
2. Keep an application open and choose 1920 × 1200 in Settings. Verify
   the same application and compositor processes remain alive. Confirm that
   the screenshot, desktop and DRM scanout all change to 1920 × 1200
   without restarting. Check for cropping and blank regions.
3. Restart from the installed disk. Verify 1920 × 1200 at the greeter and
   in the signed-in session. Compare the output reported by `finn-mcp`
   with a hypervisor screenshot and the DRM CRTC state where available.
4. Switch back and repeat. Test another account and an unsupported mode.
   A rejected request must leave the saved configuration intact.

Run `tests/unit/test_display_modes` for parsing and mode selection. On Linux
with the helper built, `python3 tests/test_display_helper.py` also checks
authorization and writes inside private user and mount namespaces. It skips
that portion when the host lacks the required namespace support or paths.
