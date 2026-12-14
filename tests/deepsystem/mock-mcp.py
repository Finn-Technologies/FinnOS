#!/usr/bin/env python3
"""Offline JSON-RPC fixture. Reject pixel access or arbitrary input."""
import json
import sys


def receive():
    return json.loads(sys.stdin.readline())


def reply(msg, result):
    print(json.dumps(dict(jsonrpc="2.0", id=msg["id"], result=result)), flush=True)


init = receive()
assert init["method"] == "initialize"
reply(init, {"protocolVersion": init["params"]["protocolVersion"]})
assert receive()["method"] == "notifications/initialized"
call = receive()
assert call["method"] == "tools/call"
params = call["params"]
if params["name"] == "system_snapshot":
    assert params["arguments"] == {}
    content = json.dumps(dict(
        desktop=1, width=1440, height=900,
        windows=[dict(id=12, title="Weekly plan", app="Notes", focused=True)],
        apps=[dict(id="notes", name="Notes")]))
else:
    assert params == {"name": "desktop_actions", "arguments": {"steps": [{"action": "focus", "id": 12}]}}
    content = "Actions delivered"
reply(call, {"content": [{"type": "text", "text": content}]})
