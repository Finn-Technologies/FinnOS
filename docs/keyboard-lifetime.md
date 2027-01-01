# Installed desktop focus regression

On the ARM64 QEMU desktop, starting the twelve registry applications plus
additional desktop entries exposed two compositor crashes. One stack ended
in `QWaylandSurface::resource()` during `QWaylandKeyboardPrivate::checkFocusResource`
when a new keyboard resource was bound. Another reached
`QQmlAbstractBinding::removeFromObject()` during `QQuickRepeater::modelUpdated`
while inserting an xdg toplevel. These stacks identify where Qt failed;
they do not establish that the two failures have a single cause.

The compositor observes surface lifetime independently of the window model.
It clears matching seat and keyboard focus synchronously on surface destruction,
including for subsurfaces. The QML delegate defers its initial focus request
until construction is complete. It checks visibility, current model focus and
surface lifetime before taking focus.

## Reproduce the load

Use an empty, disposable, signed-in FinnOS desktop with all twelve applications
installed. This launches real applications, including a browser, and leaves
them open. The default command runs locally as the session user:

```sh
python3 tests/check-keyboard-lifetime.py --capture after.jpg
```

For the heavier load, install the CUPS desktop entry and Vulkan tools in
the guest. Pass an SSH command after `--` when testing from a host:

```sh
python3 tests/check-keyboard-lifetime.py --capture loaded.jpg \
  --extra linux:cups --extra linux:vkcube --extra linux:vkcubepp \
  -- ssh -F "$config" lima-finnos sudo -u finn /usr/local/bin/finn-mcp
```

The test waits for startup windows to settle, checks the twelve application
identities and minimum total window count, focuses each window through MCP,
then verifies a fresh frame and that the clients are still mapped. Compare
`systemctl show finn-comp -p MainPID -p NRestarts` before and after each
round. Close the clients between rounds. Keep the compositor running.

The ARM64 verification used Qt 6.12.1, a 1440×900 virtio DRM output and
llvmpipe. Three 15-window rounds with the classic clients and three with
the eleven staged Rust clients plus Elaris completed on the same compositor
process. Physical GPU testing and longer sessions are still needed.
