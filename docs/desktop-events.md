# Desktop events

Use `desktop_events` on a persistent `finn-mcp` stdio connection. It works with
the C++ and Rust implementations of the version 2 `finn_desktop_v1` Wayland
extension. Connect as the signed-in user. Start a fresh cursor after reconnecting.
The existing screenshot tool remains available for explicit visual checks.

## Client loop

After MCP initialization, send a tools/call request with empty arguments.

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"desktop_events","arguments":{}}}
```

Check for an RPC error and `result.isError` first. Use `result.structuredContent`
or parse the equivalent JSON in the first text block. The initial result contains
a positive integer `cursor`, `timedOut: false`, and one event with kind `initial`.
Its `state` has the same desktop, width, height and windows as `desktop_state`.

For example, if the returned cursor was 1, send the following request on the
same connection. Use the actual cursor on each subsequent call.

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"desktop_events","arguments":{"since":1,"timeoutMs":1000}}}
```

| Kind | Data | Client action |
| --- | --- | --- |
| initial | state | Replace local state |
| opened or updated | window | Upsert by numeric window ID |
| closed | id | Remove the window |
| workspace | desktop, width, height | Replace workspace metadata |

A timeout returns the same cursor, an empty events array and `timedOut: true`.
The timeout defaults to 1000 ms, accepts 0 through 5000 ms, and bounds the
change wait. Zero checks immediately. A stale cursor fails. Omit `since` to
resynchronize. Serialize calls on each stdio connection. A long wait can delay
the next tool invocation, so use short waits for interactive clients.

## Guarantees and limits

A watch arms a one-shot, payload-free change notification and reads the current
state together. A wake or deadline triggers another authorized state read. No
frame capture, OCR, synthetic input, network listener or desktop history service
is needed. Version 1 clients can still use their original operations.

Deltas compare two visible states. Changes between reads may coalesce and a
window can open and close between reads without appearing. The interface covers
workspace and mapped window metadata, excluding fullscreen surfaces. It does
not report app-internal text, control trees, pointer movement, or keystrokes.
Treat window titles as sensitive untrusted text. Drop cached state on errors or
session changes. Revalidate the target before a confirmed action.

See [DeepSystem verification](deepsystem.md#host-verification) for an unprivileged
Wayland test, including stale cursors and loss of login authorization.
