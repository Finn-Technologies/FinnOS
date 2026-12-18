# Monitor (`finn-monitor`)

Standalone FinnOS glass system monitor built on `finn-ui` (`GlassWindow`, `GlassSidebar`, `GlassCard`, `GlassRowGroup`, `WindowControlsPill`, `finn_ui::spring`) and `finn-system`.

## Features
- `860x540` frosted glass window (`r=12`) with `210px` sidebar (Overview, Processes, Memory, Storage & Network).
- Smooth Cairo spline/area graphs with gradient fills, gridlines, and 60-sample ring buffers sampled every 1s from `/proc/stat`, `/proc/meminfo`, `/proc/net/dev`, and `/proc/diskstats`.
- Live process table with search filter, column sorting (`Name`, `PID`, `CPU%`, `RSS`), and confirmed `SIGTERM` termination (strictly refuses `PID <= 1`).
- Zero fake metrics — missing counters remain unavailable.

## Build & Test
```sh
cargo test -p finn-monitor
cargo build --release -p finn-monitor
```
