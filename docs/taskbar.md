# Desktop taskbar

The desktop work area reserves the height returned by
`compute_docked_bar_height` in output pixels. Its scale is the greater of
the output scale and the user's display scale. The shell converts this
reservation to logical pixels once for the docked glass and its input mask.
The icon row and floating pills still follow the user's scale.

## Check the work area

1. At 1280 × 800, maximize Settings and change Display from 100% to 75%.
   Repeat in reverse. At both scales the window should end at y = 748
   (exclusive) and the full-width bar should cover the last 52 rows. Check
   the edges in a screenshot and compare the window in `windows.tsv` with
   the glass in `blur-rects.tsv` under the compositor state directory.
2. Snap a window to each side. Its bottom edge should meet the bar. At
   higher scales repeat the check with a narrower output and enough open
   windows to shrink the icon row.
3. Request fullscreen from a Wayland client. Its content should cover the
   whole output through the bottom row. Exiting fullscreen should restore
   the previous work area.

Run `make -C tests/unit test_shell_dock && tests/unit/test_shell_dock` for
the display-independent geometry checks.

## Moving windows and icons

The shell samples the transformed taskbar row and its app icons after Qt
updates the frame. The glass, input region and minimize targets use these
coordinates while a window moves or a new icon stretches the row. The
compositor receives window IDs and icon centres in `dock-targets.tsv`.

Restore Settings and drag it across the bottom of the display. Check that
the area under the bar follows the window edge, including when the window
changes sides without leaving the bar. Move it above the bar and close it.
Check the floating pills against the wallpaper. Open an unpinned app and
check that its minimize target lands on the correct side of the separator.
At 200% on 1280 × 800, the clock and all four floating surfaces should
remain fully visible with at least 12 output pixels on either side.

## Hover previews

Tooltips, window previews and context menus register their glass items with
the shell. Each frame, the shell maps visible items through their parents'
transforms. The blur and the input bridge between a preview and its icon
use these same bounds. A fading item can coexist with its replacement
until it disappears or its delegate is destroyed.

At 75% and 100%, move across pinned and running apps, enter a preview,
then leave the taskbar. Repeat on the empty desktop and over a maximized
window. Only the visible glass should blur the content beneath it. When
the fade finishes the hover rectangle should disappear. Check the same
sequence while closing the last window of an unpinned app.
Right-click a pinned app, then click the desktop or press Escape.
Both actions should close the context menu and restore input to the app.

With Qt Quick installed, run `make -C tests/unit test_popover_blur`
and `tests/unit/test_popover_blur` to test the transformed geometry and
delegate lifetime offscreen.
