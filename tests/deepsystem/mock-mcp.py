#!/usr/bin/env python3
"""Reject pixel access, changes to stale windows and arbitrary input."""
import json
import sys


def receive():
    line = sys.stdin.readline()
    if not line:
        sys.exit(0)
    return json.loads(line)


def reply(msg, result):
    print(json.dumps(dict(jsonrpc="2.0", id=msg["id"], result=result)), flush=True)


init = receive()
assert init["method"] == "initialize"
reply(init, {"protocolVersion": init["params"]["protocolVersion"]})
assert receive()["method"] == "notifications/initialized"
window = dict(id=12, title="Weekly plan", app="Notes", focused=False)
state = dict(desktop=1, width=1440, height=900, windows=[window])
while True:
    call = receive()
    assert call["method"] == "tools/call"
    params = call["params"]
    name, args = params["name"], params["arguments"]
    if name == "system_snapshot":
        assert args == {}
        data = dict(state, apps=[dict(id="notes", name="Notes")])
    elif name == "desktop_events":
        if args:
            assert args == dict(since=1, timeoutMs=1000)
            assert window["focused"]
            data = dict(cursor=2, events=[dict(kind="updated", window=window)])
        else:
            data = dict(cursor=1, events=[dict(kind="initial", state=state)])
    else:
        assert name == "desktop_actions" and args == {"steps": [{"action": "focus", "id": 12}]}
        window["focused"] = True
        data = "Actions delivered"
    reply(call, {"content": [{"type": "text", "text": json.dumps(data)}]})
