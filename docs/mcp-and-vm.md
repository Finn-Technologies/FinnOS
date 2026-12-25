# MCP Server & VM Workflow

**`finn-mcp`** (`/usr/local/bin/finn-mcp`, symlinked at `/usr/bin/finn-mcp`) is the default interface for AI agents and automated tools to inspect, screenshot, launch apps on, and interact with a live FinnOS desktop.

It speaks **JSON-RPC 2.0 (MCP)** over stdio, connects lazily to `finn-comp` via the `finn_desktop_v1` Wayland protocol (`/run/finn/wayland-0`) and to `finn-session` via `$XDG_RUNTIME_DIR/finn/session.sock`, and exits cleanly when stdin closes. There is no background daemon, no TCP listener, no bundled AI model, and no API key.

---

## 1. Choosing Your Connection Mode

### Mode A: Native FinnOS Machine
When your AI agent or MCP client runs directly on FinnOS (`/etc/os-release` contains `ID=finnos`), configure the client to spawn `finn-mcp` directly:

```json
{
  "mcpServers": {
    "finnos": {
      "command": "/usr/local/bin/finn-mcp"
    }
  }
}
```

### Mode B: macOS, Windows, or Linux Host → FinnOS VM over SSH
When developing on macOS, Windows, or another Linux distribution, FinnOS runs inside a Linux VM. Connect MCP over a single persistent, non-interactive SSH session (`BatchMode=yes`, `-T`, no X forwarding, and no noisy shell startup banners on stdout):

**Standard SSH target (VMware Fusion/Workstation, QEMU, or LAN host):**
```json
{
  "mcpServers": {
    "finnos": {
      "command": "ssh",
      "args": ["-T", "-o", "BatchMode=yes", "finn@10.211.55.6", "/usr/local/bin/finn-mcp"]
    }
  }
}
```

**Apple Silicon macOS Lima VM (`vm/dev.sh`):**
```json
{
  "mcpServers": {
    "finnos": {
      "command": "ssh",
      "args": [
        "-T",
        "-o", "BatchMode=yes",
        "-F", "/Users/<you>/.lima/finnos/ssh.config",
        "lima-finnos",
        "/usr/local/bin/finn-mcp"
      ]
    }
  }
}
```

Replace the user, IP/host, or Lima SSH config path with your actual VM target. `finn-mcp` uses the absolute Wayland socket path (`/run/finn/wayland-0`) and falls back to `/run/user/<uid>` when SSH omits `XDG_RUNTIME_DIR`.

---

## 2. Agent Playbook: Missing, Stopped, or Unknown VMs

When an AI agent starts on macOS, Windows, or a non-FinnOS host, it must **never** assume a VM is running or guess an IP address. Follow this exact sequence:

1. **Check native vs. host OS:** inspect `/etc/os-release` (on Linux) or `uname -s`. If `ID=finnos`, use Mode A directly.
2. **Check configured environment variables:** check `FINN_HOST` and `FINN_SSH_OPTS`. Test reachability quickly without blocking:
   ```sh
   ssh ${FINN_SSH_OPTS:-} -o BatchMode=yes -o ConnectTimeout=3 "${FINN_HOST:-finn@10.211.55.6}" true
   ```
3. **Check Lima on Apple Silicon macOS:** run `limactl list`.
   - If `finnos` is `Running`, derive `DIR=$(limactl list --format '{{.Dir}}' finnos)` and use `FINN_HOST=lima-finnos` with `FINN_SSH_OPTS="-F $DIR/ssh.config"`.
   - If `finnos` is `Stopped`, start it with `limactl start --tty=false finnos`.
   - If no Lima instance exists and the user wants one provisioned, run `vm/dev.sh` (requires `brew install lima qemu`; starts, deploys, and watches source edits).
4. **If no VM is installed, running, or reachable:**
   - Do **not** fabricate UI verification results.
   - Run all host-compatible checks locally (`make lint`, `make test`, `make test-unit` where supported).
   - Tell the user clearly that no running FinnOS VM was found, provide the exact setup command (`vm/dev.sh` on Apple Silicon macOS, or `vm/create-dev-vm.sh [name] [finnos.iso]` on x86_64 VMware), or ask for their VM's `FINN_HOST` SSH target.

---

## 3. Deploying Changes & Capturing Screenshots

Before testing a code change on the VM, sync, build, install, and restart the session:

```sh
FINN_HOST=finn@10.211.55.6 vm/deploy.sh
```

Or with Lima:
```sh
DIR="$(limactl list --format '{{.Dir}}' finnos)"
FINN_HOST="lima-finnos" FINN_SSH_OPTS="-F $DIR/ssh.config" vm/deploy.sh
```

Pass `--no-restart` to build and install without restarting the active graphical session. If you only need a quick PNG screenshot outside MCP, run `vm/shot.sh out.png` (uses `grim` on `/run/finn/wayland-0` with fallback to `/run/finn/state/capture-request`).

---

## 4. Security & Access Control

**Only connect MCP clients you trust with the entire signed-in account.** Screenshots can expose private windows, and input actions can drive any focused app including Terminal.

- The graphical session must be **signed in and unlocked**.
- `finn-comp` (`src/comp/desktop.cpp`) checks `wl_client_get_credentials` UID against `/run/finn/login-user` on every request, and refuses root, other users, locked sessions, or pending logout/lock requests.
- `initialize`, `ping`, and `tools/list` work before graphical login; desktop inspection and input require an active unlocked session.
- Screenshot pixels are transferred from `finn-comp` to `finn-mcp` over an anonymous `memfd_create` file descriptor — never written to disk.

---

## 5. MCP Tool Reference (`finn-mcp` v1.0.0)

Supported MCP protocol versions: `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`.

| Tool | Read-Only | Input | Behavior |
| :--- | :---: | :--- | :--- |
| `system_snapshot` | Yes | `{}` | Returns the text JSON workspace and windows from desktop state, installed `apps` and named `actions`. Rechecks the unlocked session after reading the catalogue. No frame capture. |
| `desktop_state` | Yes | `{}` | Returns `{width, height, desktop, windows: [{id, app, title, x, y, width, height, desktop, focused, minimized, maximized}]}` without capturing pixels. Desktop indices start at `0` (`-1` = pinned). Window IDs are compositor-local. |
| `screenshot` | Yes | `{maxWidth?: 320..8192}` | Captures a base64 JPEG (quality 82, default `maxWidth: 1280`) plus `{width, height, imageWidth, imageHeight}`. |
| `list_apps` | Yes | `{}` | Returns installed catalogue apps `[{id, name}]` from `finn-session`. |
| `launch_app` | No | `{id: string (1..512)}` | Launches an installed app asynchronously via `finn-session`. Poll `desktop_state` for the new window before acting. |
| `desktop_actions` | No | `{steps: Step[1..64], screenshot?: bool, maxWidth?: 320..8192}` | Executes an ordered batch of input actions in output coordinates and optionally returns a final screenshot. |
| `terminal_config_read` | Yes | `{}` | Reads `~/.config/finn/finn-terminal.conf` and returns `{path, exists, config, text}` with typed values and raw comments. |
| `terminal_config_update` | No | `{changes: {key: value, ...}}` | Validates and updates `~/.config/finn/finn-terminal.conf` in place, preserving comments and unknown keys; the running terminal reloads automatically. Supports appearance, background/transparency, fonts, tabs, status bar, Fetch, Hacker effects and behaviour keys. |

### `desktop_actions` Step Types
- `{"action": "focus", "id": <window_id>}` — focuses a window, restores it if minimized, and switches to its desktop.
- `{"action": "pointer", "x": <0..32767>, "y": <0..32767>, "button"?: "left"|"right"|"middle", "scroll"?: <-50..50>}` — moves pointer and optionally clicks or scrolls vertically (`+` = up before system preferences).
- `{"action": "key", "chord": "<chord>"}` — sends modifier chords (`Ctrl`, `Alt`, `Shift`, `Meta`, e.g., `Ctrl+A`) and named keys (`Enter`, `Escape`/`Esc`, `Tab`, `Space`, `Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Up`/`Down`/`Left`/`Right`, `F1`–`F12`).
- `{"action": "type", "text": "<1..512 chars>"}` — types printable characters, `\t`, and `\n` using the live desktop XKB layout/variant. Characters requiring compose sequences or an IME fail validation before any step runs.
- `{"action": "wait", "ms": <1..2000>}` — pauses between transitions.

### Coordinate Scaling & Batch Limits
- **Coordinate scaling:** Always scale screenshot pixel coordinates to output coordinates before clicking:
  `x_out = round(x_img * width / imageWidth)`, `y_out = round(y_img * height / imageHeight)`.
- **Batch validation & limits:** Max `64` steps, max `512` chars per string, max `1024` expanded actions (including individual typed characters), max `5000 ms` total explicit wait. The entire batch is validated before any input is delivered. Clicks pause `25 ms` before the next action; an optional trailing screenshot waits `50 ms` for repaint unless the final step was an explicit `wait`.
- **Current limitations:** No accessibility tree, no pointer drag gesture, and no arbitrary Unicode/IME text injection. Leave physical modifier keys and Caps Lock off during automation.

## Graphics on UTM

Shut down the guest before changing the virtual display. For ARM64 QEMU
guests, select the accelerated VirtIO RAM framebuffer (virtio-ramfb-gl).
The non-GL device exposes a display without accelerated rendering.
Keep the EGLFS compositor path when the virtual GPU advertises VirGL.

Check each API independently inside the guest with the mesa-utils and
vulkan-tools diagnostics installed.

    journalctl -k -b | grep -E 'virgl|virtio_gpu'
    eglinfo -B
    vulkaninfo --summary

VirGL handles OpenGL. Vulkan needs host Venus support, blob resources,
host-visible memory and the guest vulkan-virtio driver. A render node alone
does not establish acceleration. llvmpipe and lavapipe are CPU renderers.
A browser may reject a virtual GPU even when the guest reports acceleration.

If GBM reports VirGL but Wayland reports llvmpipe, check whether Qt offers
DMA-BUF. On a VirGL guest with EGL_EXT_image_dma_buf_import_modifiers and
Qt's linux-dmabuf-v1 compositor plugin, use `sudo systemctl edit finn-comp`
to add this guest-specific override.

    [Service]
    Environment=QT_WAYLAND_CLIENT_BUFFER_INTEGRATION=linux-dmabuf-v1

Save work and reboot. From a signed-in desktop, check the Wayland section
of `eglinfo -B` for VirGL and run `vkcube --wsi wayland --c 60` to verify
presentation on Venus. If the display fails, remove the override over SSH,
run `sudo systemctl daemon-reload` and reboot.

### Virtual keyboard layouts

The Linux Rust compositor accepts a single XKB layout and optional variant,
for example `finn-comp-rs --headless --layout de --variant nodeadkeys`.
It requires xkbcli and the matching keyboard definitions. An explicitly
requested map that cannot compile stops startup. Without options the virtual
seat requests US and offers only a pointer if the keyboard is unavailable.

The Rust MCP client resolves character keys using the layout and variant
returned by the unlocked compositor. For nondefault maps it loads libxkbcommon
and looks up unmodified, Shift, AltGr and Shift+AltGr keys before sending the
batch. It rejects unmappable text. Compose sequences, IMEs, multiple active
groups and live keymap changes are still unsupported. For a live VTE check,
run `tests/check-native-terminal.py` with Python and add `--layout de`.
