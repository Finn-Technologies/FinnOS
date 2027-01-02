"""Destructive test on a fresh FinnOS ARM64 QEMU disk. Discard the disk afterwards."""
import fcntl
import os
from pathlib import Path
import pwd
import runpy
import secrets
import struct
import subprocess
import sys
import time


root = Path(__file__).resolve().parents[1]
login = runpy.run_path(str(root / "tests/check-rust-login.py"))
native = runpy.run_path(str(root / "tests/check-native-wayland.py"))
run, wait, active, shared = (login[key] for key in ("run", "wait", "active", "shared"))
user = login["name"]
authority = shared("kLoginAuthBinPath")
store = authority.parent / ".finn-services"
broker = Path((root / "base/finn-session.service").read_text().split("\nExecStart=")[1].splitlines()[0])
tool = [sys.executable, "-I", root / "tools/finn-rust-services"]
qa = Path("/root/finn-image-qa")


def process(unit):
    pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
    return Path("/proc") / pid


def check_services(uid, rust):
    for unit, path in (("finn-login-auth", authority), ("finn-session", broker)):
        assert path.is_symlink() == rust
        assert (process(unit) / "exe").samefile(path)
        if rust:
            assert path.samefile(store / "rust" / path.name)
    for unit in login["units"]:
        # The bootstrap manager uses linger until a real account owns the session.
        if unit == "finn-user-runtime" and not login["marker"].exists():
            continue
        assert active(unit) and process(unit).stat().st_uid == uid, unit
    print("Verified running login authority and broker; desktop UID:", uid)


def logout(uid):
    sock = Path(f"/run/user/{uid}") / shared("kSessionDirectory") / shared("kSessionSocket")
    broker_process = process("finn-session")
    shell_process = process("finn-shell")
    assert sock.is_socket() and sock.stat().st_uid == uid and sock.stat().st_mode & 0o777 == 0o600
    reply = run("runuser", "-u", user, "--", "python3", "-c",
                "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); "
                "s.sendall(b'LOGOUT\\n'); print(s.recv(128).decode().strip())", str(sock))
    assert reply.strip() == "OK logging out"
    wait(login["signed_out"], "greeter not restored")
    # Window-independent publishers must still be scoped to the login.
    assert not broker_process.exists() and not shell_process.exists()
    wait(lambda: not os.path.lexists(sock), "logout left a session socket")
    print("Broker logout, session process teardown, socket revocation and greeter recovery passed")


def lock_cycle(password):
    cmd = ["runuser", "-u", user, "--", "/usr/local/bin/finn-mcp"]
    with native["process"](cmd, os.environ.copy(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           text=True) as proc, open("/dev/uinput", "wb", buffering=0) as keyboard:
        desk = native["Desktop"](proc, qa, 1)

        def locked():
            try:
                desk.windows()
                return False
            except RuntimeError as error:
                if "Requires your unlocked FinnOS desktop" not in str(error):
                    raise
                return True

        # A standard Linux virtual keyboard avoids adding test packages to the image.
        keys = {c: start + i for start, row in ((16, "qwertyuiop"), (30, "asdfghjkl"),
                                                (44, "zxcvbnm")) for i, c in enumerate(row)}
        fcntl.ioctl(keyboard, 0x40045564, 1)
        for key in range(1, 58):
            fcntl.ioctl(keyboard, 0x40045565, key)
        fcntl.ioctl(keyboard, 0x405C5503, struct.pack("HHHH80sI", 3, 1, 1, 1, b"Image QA", 0))
        fcntl.ioctl(keyboard, 0x5501)

        def submit(text):
            for key in [*(keys[c] for c in text), 28]:
                for down in (1, 0):
                    keyboard.write(struct.pack("llHHi", 0, 0, 1, key, down))
                    keyboard.write(struct.pack("llHHi", 0, 0, 0, 0, 0))
                    time.sleep(.025)

        assert desk.call("launch_app", id="calculator")[0]["text"] == "Launch accepted"
        wait(lambda: any("calculator" in w["app"].lower() and w["focused"] for w in desk.windows()),
             "Calculator did not receive focus")
        time.sleep(1)
        shared("kLockRequestPath").write_text("lock\n")
        wait(locked, "MCP still accessible")
        time.sleep(1)
        submit("incorrect")
        time.sleep(4)
        assert locked()
        submit(password)
        wait(lambda: not locked(), "password did not unlock")
        time.sleep(1)
        assert any("calculator" in w["app"].lower() for w in desk.windows())
        (qa / "unlocked.jpg").write_bytes(desk.screenshot())
        print("Lock denied MCP, wrong password refused, correct password restored Calculator")
        proc.stdin.close()
        proc.wait(timeout=10)


def main():
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert Path("/run/finn-disposable-qa").is_file()
    assert (store / "image").is_file() and not login["marker"].exists()
    assert not shared("kSystemOobeCompletePath").exists()
    assert not shared("kPrimaryUserPath").exists() and not Path("/home/" + user).exists()
    assert subprocess.run(["getent", "passwd", user], capture_output=True).returncode == 2
    assert run(*tool, "status").strip() == "Rust services installed"
    qa.mkdir(mode=0o700)
    wait(lambda: subprocess.run(["pgrep", "-x", "-u", "finn", "finn-oobe"],
                               capture_output=True).returncode == 0, "setup UI missing")
    assert not active("finn-greeter")
    check_services(pwd.getpwnam("finn").pw_uid, True)
    helper = shared("kOobeApplyHelperPath")
    password = "".join(secrets.choice("abcdefghijkmnoprstuvw") for _ in range(24))
    # Submit the wizard's record through its installed sudo rule.
    run("runuser", "-u", "finn", "--", "sudo", "-n", helper,
        input=f"username={user}\nfull_name=FinnOS QA\npassword={password}\nlocale=en_US.UTF-8\nkb_layout=us\n")
    uid = pwd.getpwnam(user).pw_uid
    wait(lambda: active("finn-shell") and process("finn-shell").stat().st_uid == uid,
         "no session handoff")
    assert shared("kSystemOobeCompletePath").is_file()
    assert shared("kPrimaryUserPath").read_text().strip() == user
    assert not Path("/etc/sudoers.d/finn-oobe").exists()
    assert "wheel" in run("id", "-Gn", user).split()
    assert login["marker"].read_text() == f"{user}\n{uid}\n"
    print("First boot created administrator, retired setup rule and handed off the desktop")
    check_services(uid, True)
    logout(uid)
    login["auth"]("incorrect", "ERR auth-failed")
    login["auth"](password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "greeter remained active")
    check_services(uid, True)
    lock_cycle(password)
    logout(uid)
    originals = {p: (store / "original" / p.name).read_bytes() for p in (authority, broker)}
    print(run(*tool, "rollback").strip())
    assert not store.exists() and all(p.read_bytes() == data for p, data in originals.items())
    login["auth"](password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "original greeter remained active")
    check_services(uid, False)
    logout(uid)
    print("Original executables, PAM login and logout verified after rollback")
    assert run("systemctl", "show", "finn-comp", "-p", "NRestarts", "--value").strip() == "0"
    print("Compositor automatic restarts: 0")


if __name__ == "__main__":
    main()
