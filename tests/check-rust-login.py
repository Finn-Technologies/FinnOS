"""Destructive test for a disposable ARM64 QEMU guest with a dedicated QA user.

Run as root, from a separate administrator's SSH connection. The guest must
already be at the greeter with the candidate daemon running. Never pass the
password on the command line.
"""
import json
import os
from pathlib import Path
import pwd
import secrets
import subprocess
import time


def shared(key):
    header = Path(__file__).resolve().parents[1] / "src/common/paths.hpp"
    return Path(header.read_text().split(f' {key} = "', 1)[1].split('"', 1)[0])


marker = shared("kLoginMarkerPath")
request = shared("kLogoutRequestPath")
units = ("finn-session", "finn-user-runtime", "finn-shell", "finn-wallpaper")
overrides = [shared("kSystemdUnitDir") / f"{u}.service.d/10-login-user.conf" for u in units]
name = "finnqa"


def run(*cmd, **kwargs):
    return subprocess.check_output(cmd, timeout=60, text=True, **kwargs)


def wait(check, description):
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(.2)
    raise RuntimeError(description)


def active(unit):
    return run("systemctl", "show", unit, "-p", "ActiveState", "--value").strip() == "active"


def signed_out():
    return (not marker.exists() and not any(p.exists() for p in overrides)
            and not any(active(u) for u in units) and active("finn-greeter"))


def auth(secret, expected, replacement=None):
    payload = f"AUTH {name} {len(secret)}\n{secret}"
    if replacement is not None:
        payload = f"CHPASS {name} {len(secret)} {len(replacement)}\n{secret}{replacement}"
    # Use the real greeter credentials and pass the password only on stdin.
    reply = run("runuser", "-u", "greeter", "--", "python3", "-c",
                "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); "
                "s.sendall(sys.stdin.buffer.read()); print(s.recv(128).decode().strip())",
                str(shared("kLoginSocketPath")), input=payload).strip()
    if reply != expected:
        raise RuntimeError(f"Expected {expected}, received {reply}")
    print(reply, flush=True)


def main():
    if (os.geteuid() or not __debug__ or os.uname().machine != "aarch64"
            or run("systemd-detect-virt", "--vm").strip() not in ("kvm", "qemu")
            or not Path("/run/finn-disposable-qa").is_file() or marker.exists()
            or not active("finn-greeter")):
        raise RuntimeError("Requires a disposable, signed-out ARM64 QEMU test guest")
    pid = run("systemctl", "show", "finn-login-auth", "-p", "MainPID", "--value").strip()
    if Path(f"/proc/{pid}/exe").resolve() != Path("/run/finn-qa/finn-login-auth"):
        raise RuntimeError("Expected the temporary Rust login service")
    user = pwd.getpwnam(name)
    if not 1000 <= user.pw_uid < 2000 or user.pw_gecos != "FinnOS disposable QA":
        raise RuntimeError("Create the dedicated QA account first")
    password = secrets.token_urlsafe(24)
    run("chpasswd", input=f"{name}:{password}\n")
    auth("invalid", "ERR auth-failed")
    assert not marker.exists()
    replacement = secrets.token_urlsafe(24)
    auth(password, "ERR password-change-not-required", replacement)
    run("chage", "-d", "0", name)
    auth(password, "ERR password-change-required")
    # An administrator resetting the password cancels the requirement in PAM.
    password = secrets.token_urlsafe(24)
    run("chpasswd", input=f"{name}:{password}\n")
    auth(password, "ERR password-change-not-required", replacement)
    run("chage", "-d", "0", name)
    auth(password, "ERR password-change-required")
    auth(password, "ERR password-too-short", "short")
    auth("invalid", "ERR auth-failed", replacement)
    auth(password, "OK password-changed", replacement)
    assert not marker.exists() and active("finn-greeter")
    auth(replacement, "ERR password-change-not-required", password)
    auth(password, "ERR auth-failed")
    password = replacement
    print("Expired password replaced; replay and original password rejected")

    # Fail the last startup step after the real user manager and broker start.
    failure = Path("/run/systemd/system/finn-shell.service.d/99-finn-qa.conf")
    failure.parent.mkdir(exist_ok=True)
    with failure.open("x") as stream:
        stream.write("[Service]\nRestart=no\nExecStartPre=/usr/bin/false\n")
    try:
        auth(password, "ERR session-start-failed")
        wait(signed_out, "rollback left active units, a marker or stale overrides")
        print("Rollback verified: four units stopped, overrides and marker gone, greeter active")
    finally:
        failure.unlink()
        run("systemctl", "daemon-reload")
        subprocess.run(["systemctl", "reset-failed", "finn-shell"], check=False)

    auth(password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "greeter remained active")
    body = f"{name}\n{user.pw_uid}\n"
    assert marker.read_text() == body
    for unit, path in zip(units, overrides):
        assert path.stat().st_uid == 0 and path.stat().st_mode & 0o777 == 0o644
        assert f"User={name}\n" in path.read_text()
        assert active(unit)
        pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
        assert Path(f"/proc/{pid}").stat().st_uid == user.pw_uid
    auth(password, "ERR session-active")
    print("All four processes run as the authenticated user")
    rpc = [{"id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05",
            "capabilities": {}, "clientInfo": {"name": "login-qa", "version": "1"}}},
           {"method": "notifications/initialized"},
           {"id": 2, "method": "tools/call", "params": {"name": "desktop_state", "arguments": {}}}]
    response = run("runuser", "-u", name, "--", "/usr/local/bin/finn-mcp",
                   input="".join(json.dumps(dict(item, jsonrpc="2.0")) + "\n" for item in rpc))
    result = json.loads(response.splitlines()[-1])["result"]
    assert not result.get("isError"), result
    print("MCP:", result["content"][0]["text"][:100])

    # Correct contents but wrong owner must not sign the account out.
    with request.open("x") as stream:
        stream.write(body)
    wait(lambda: not request.exists(), "request not consumed")
    assert marker.read_text() == body and active("finn-session")
    print("Mismatched logout owner rejected")
    run("runuser", "-u", name, "--", "python3", "-c",
        "import pathlib,sys; pathlib.Path(sys.argv[1]).write_text('other\\n1000\\n')", str(request))
    wait(lambda: not request.exists(), "mismatched logout record not consumed")
    assert marker.read_text() == body and active("finn-session")
    print("Mismatched logout contents rejected")
    broker = Path(f"/run/user/{user.pw_uid}") / shared("kSessionDirectory") / shared("kSessionSocket")
    reply = run("runuser", "-u", name, "--", "python3", "-c",
                "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); "
                "s.sendall(b'LOGOUT\\n'); print(s.recv(128).decode().strip())", str(broker))
    assert reply.strip() == "OK logging out", reply
    wait(signed_out, "logout did not restore greeter")
    print("Broker logout verified")
    auth(password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "greeter remained active")
    run("/run/finn-qa/finn-login-auth", "--logout")
    wait(signed_out, "CLI logout did not restore greeter")
    print("Second login and CLI logout verified")


if __name__ == "__main__":
    main()
