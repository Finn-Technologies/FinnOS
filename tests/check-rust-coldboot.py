"""Three-phase destructive test for a disposable ARM64 FinnOS QEMU machine."""
import json
import os
from pathlib import Path
import pwd
import runpy
import secrets
import subprocess
import sys
import time

root = Path(__file__).resolve().parents[1]
ops = runpy.run_path(str(root / "tools/finn-rust-services"))
login = runpy.run_path(str(root / "tests/check-rust-login.py"))
run, wait, active = (login[key] for key in ("run", "wait", "active"))
shared, digest, prop = (ops[key] for key in ("shared", "digest", "prop"))
tool = ["python3", "-I", str(root / "tools/finn-rust-services")]
qa = Path("/root/finn-coldboot-qa")
boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
auth = shared("kLoginAuthBinPath")
broker = Path(prop("finn-session", "ExecStart").split("path=", 1)[1].split()[0])
paths = [auth, shared("kOobeApplyHelperPath"), broker]
user = login["name"]


def hashes():
    return {str(p): digest(p) for p in paths}


def process(unit):
    return Path("/proc") / prop(unit, "MainPID") / "exe"


def record(phase):
    (qa / phase).write_text(json.dumps({"boot": boot, "hashes": hashes()}))
    print(phase, boot, flush=True)


def prepare():
    assert not qa.exists() and not os.path.lexists("/home/" + user)
    assert subprocess.run(["getent", "passwd", user], capture_output=True).returncode == 2
    assert run(*tool, "status").strip() == "No managed deployment"
    assert all(not p.is_symlink() for p in paths)
    qa.mkdir(mode=0o700)
    record("original")
    print(run(*tool, "install").strip())
    assert all(p.is_symlink() for p in paths)
    for path, binary in zip(paths, ("finn-login-auth", "finn-oobe-apply", "finn-session-rs")):
        assert digest(path) == digest(root / "rust/target/release" / binary)
    assert process("finn-login-auth").samefile(auth)
    record("installed")


def verify(rust):
    before = json.loads((qa / ("installed" if rust else "original")).read_text())
    last = json.loads((qa / ("installed" if rust else "restored")).read_text())
    assert boot != last["boot"], "power-cycle the guest before verification"
    assert hashes() == before["hashes"] and all(p.is_symlink() == rust for p in paths)
    assert process("finn-login-auth").samefile(auth)
    assert not prop("finn-login-auth", "DropInPaths")
    print("New boot:", boot, run(*tool, "status").strip(), flush=True)
    run("useradd", "-m", "-s", "/bin/bash", "-G", "finn", "-c", "FinnOS disposable QA", user)
    try:
        password = secrets.token_urlsafe(24)
        run("chpasswd", input=f"{user}:{password}\n")
        login["auth"]("invalid", "ERR auth-failed")
        login["auth"](password, "OK logged-in")
        wait(lambda: not active("finn-greeter"), "greeter remained active")
        uid = pwd.getpwnam(user).pw_uid
        assert login["marker"].read_text() == f"{user}\n{uid}\n"
        for unit in login["units"]:
            assert active(unit) and process(unit).parent.stat().st_uid == uid
        assert process("finn-session").samefile(broker)
        if rust:
            denied = subprocess.run([*tool, "rollback"], capture_output=True, text=True)
            assert denied.returncode != 0 and "sign out" in denied.stderr
            assert process("finn-session").samefile(broker) and hashes() == before["hashes"]
            print("Rollback refused while the desktop was active")
        native = runpy.run_path(str(root / "tests/check-native-wayland.py"))
        with native["process"](["runuser", "-u", user, "--", "/usr/local/bin/finn-mcp"],
                               os.environ.copy(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               text=True) as proc:
            desktop = native["Desktop"](proc, qa, 1)
            assert desktop.call("launch_app", id="calculator")[0]["text"] == "Launch accepted"
            wait(lambda: any("calculator" in w["app"].lower() and w["focused"]
                             for w in desktop.windows()), "Calculator unavailable")
            time.sleep(2)
            frame = desktop.screenshot()
            (qa / ("rust.jpg" if rust else "original.jpg")).write_bytes(frame)
            print(f"UID {uid} owns all four units; Calculator focused, {len(frame)} frame bytes")
            proc.stdin.close()
            proc.wait(timeout=10)
        sock = Path(f"/run/user/{uid}") / shared("kSessionDirectory") / shared("kSessionSocket")
        reply = run("runuser", "-u", user, "--", "python3", "-c",
                    "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); "
                    "s.sendall(b'LOGOUT\\n'); print(s.recv(128).decode().strip())", str(sock))
        assert reply.strip() == "OK logging out"
        wait(login["signed_out"], "logout did not restore greeter")
        print("Broker logout, greeter recovery and removal of session state passed")
    finally:
        if login["marker"].exists() and login["marker"].read_text().splitlines()[0] == user:
            run(auth, "--logout")
        run("userdel", "-r", user)
        run("systemctl", "restart", "finn-greeter")
    for unit in ("finn-comp", "finn-login-auth", "finn-greeter"):
        assert active(unit) and prop(unit, "NRestarts") == "0", unit
    print("Compositor, authority and greeter: zero automatic restarts")
    if rust:
        print(run(*tool, "rollback").strip())
        assert hashes() == json.loads((qa / "original").read_text())["hashes"]
        record("restored")
    else:
        print("Original hashes and post-rollback cold boot verified")


if __name__ == "__main__":
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert Path("/run/finn-disposable-qa").is_file() and login["signed_out"]()
    if sys.argv[1:] == ["install"]:
        prepare()
    elif sys.argv[1:] in (["rust"], ["original"]):
        verify(sys.argv[1] == "rust")
    else:
        raise SystemExit("Expected install, rust or original")
