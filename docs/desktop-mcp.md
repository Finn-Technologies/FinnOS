# Use the FinnOS desktop from an MCP client

The normal Linux build and install ship `finn-mcp` and the matching
`finn-comp` Wayland extension. Sign in graphically and unlock the desktop.
A client starts one server per connection. It exits when stdin closes.
There is no service to enable, network listener, bundled model or API key.

## Connect

For a client running on FinnOS, add this entry to its MCP configuration.

```json
{
  "mcpServers": {
    "finnos": { "command": "/usr/local/bin/finn-mcp" }
  }
}
```

For a remote client, use the SSH configuration below instead. Replace
`alice@desktop` with the signed-in account and host. SSH must already work
without interactive prompts. Use a known host key and keep shell startup
messages off stdout.

```json
{
  "mcpServers": {
    "finnos": {
      "command": "ssh",
      "args": ["-T", "-o", "BatchMode=yes", "alice@desktop", "/usr/local/bin/finn-mcp"]
    }
  }
}
```

Keep the connection open. Each tool call then uses the existing SSH session.
The server uses the absolute FinnOS display path and defaults to
`/run/user/<uid>` when SSH omits `XDG_RUNTIME_DIR`. No X forwarding is needed.

## Desktop access

**Only connect clients you trust with the entire signed-in account.**
Screenshots can disclose private content. Input can operate any focused app,
including Terminal. The Wayland extension is available to processes running
as the signed-in user, with no separate per-app consent prompt. The compositor
checks the Wayland peer UID against the login marker and checks lock and
pending logout state for each request. Root and other users are refused.
Tool discovery and ping work before login. App discovery and launch use the
existing session broker after a desktop access check.

## Fast interaction

Start with `desktop_state` for the output size, current desktop and mapped,
non-fullscreen windows. It reads the live workspace without capturing pixels.
Window bounds are target coordinates during animations. Desktop indices start
at zero and −1 means pinned. Window IDs are local to the compositor.
Use `list_apps` for installed catalogue IDs, then `launch_app` with
`{"id":"calculator"}`. Launch is asynchronous. Check for the new window
before acting.

Use `screenshot` for a JPEG with a default maximum width of 1280 pixels.
Set `maxWidth` between 320 and 8192. To click an image point, multiply its x
by `width / imageWidth` and y by `height / imageHeight` from the accompanying
text. Round to integer output coordinates inside the screen.

Send a sequence in one `desktop_actions` call. For example, with Calculator
focused and cleared, the following arguments enter an expression and return
a reduced screenshot with the result.

```json
{
  "steps": [
    { "action": "type", "text": "123+45" },
    { "action": "key", "chord": "Enter" }
  ],
  "screenshot": true,
  "maxWidth": 800
}
```

- `focus` takes a window `id`, restores a minimized window and switches to its desktop.
- `pointer` takes `x` and `y`. Add `button` (`left`, `right` or `middle`) for a click,
  or `scroll` for −50 to 50 vertical wheel steps. Positive is up before system preferences.
- `key` accepts Ctrl, Alt, Shift and Meta chords such as `Ctrl+A`, plus arrows,
  Enter, Escape, Tab, Space, Backspace, Delete, Insert, Home, End, PageUp,
  PageDown and F1–F12. `type` takes text directly. The server reads the
  desktop keyboard layout and variant for each batch, and uses XKB to resolve
  ordinary, Shift and AltGr keys. Tab and newline send Tab and Enter.
  Characters requiring compose sequences or an input method fail before any
  step is sent. Leave physical modifiers and Caps Lock off during automation.
- `wait` takes `ms` from 1 to 2000. Use it for slower transitions. Input delivery
  does not guarantee an app has repainted. An optional final screenshot allows
  50 ms for rendering unless the last action was an explicit wait.

Batches allow 64 steps, 512 characters per string, 1024 expanded actions and
5000 ms of explicit waits. Invalid input is rejected before dispatch.
Runtime failures can leave earlier actions applied. Inspect state before retrying.
There is no accessibility tree, drag gesture or arbitrary Unicode text insertion.
