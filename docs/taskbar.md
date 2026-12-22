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
