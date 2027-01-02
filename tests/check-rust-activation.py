"""Use the installed unit files and canonical paths on a disposable ARM64 QEMU guest."""
import hashlib
import os
from pathlib import Path
import pwd
import runpy
import secrets
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
test = runpy.run_path(str(root / "tests/check-rust-login.py"))
shared, run, active, wait = (test[k] for k in ("shared", "run", "active", "wait"))
marker, user = test["marker"], test["name"]
authority = shared("kLoginAuthBinPath")
setup = shared("kOobeApplyHelperPath")
release = root / "rust/target/release"


def executable(unit):
    pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
    return Path(f"/proc/{pid}/exe")


def command(*args, actor=None, expected=0):
    prefix = ["runuser", "-u", actor, "--"] if actor else []
    result = subprocess.run([*prefix, authority, *args], capture_output=True, timeout=60)
    if result.returncode != expected:
        raise RuntimeError((args, result.returncode, result.stderr.decode()))


def conditions(signed_in):
    before = marker.read_bytes() if marker.exists() else None
    command("--may-start-greeter", actor="greeter", expected=int(signed_in))
    command("--may-start-session", actor=user, expected=int(not signed_in))
    assert before == (marker.read_bytes() if marker.exists() else None)


def exercise(broker, staged):
    conditions(False)
    # Show the unit users a first-boot state in a private mount namespace.
    # The real guest stays provisioned throughout this check.
    state = shared("kSystemOobeCompletePath").parent
    with tempfile.TemporaryDirectory(dir="/run", prefix="finn-pre-setup-") as tmp:
        Path(tmp).chmod(0o755)
        (Path(tmp) / shared("kInstalledPath").name).touch()
        for actor, option, status in (("greeter", "--may-start-greeter", 1),
                                      ("finn", "--may-start-session", 0)):
            result = subprocess.run(["unshare", "--mount", "--propagation", "private",
                                     "sh", "-ec", 'mount --bind "$1" "$2"\n'
                                     'exec runuser -u "$3" -- "$4" "$5"', "condition",
                                     tmp, state, actor, authority, option], timeout=10)
            assert result.returncode == status
    print("Pre-setup guards permit the bootstrap session and exclude the greeter")
    for op in (["--login-user", user], ["--logout"], ["--clear-lock-state"]):
        command(*op, actor=user, expected=77)
    command("--login-user", expected=2)
    command("--login-user", user, "--unexpected", expected=2)
    command("--login-user", user, expected=1)  # useradd leaves the account locked
    assert test["signed_out"]()
    command("--clear-lock-state")
    print("Signed-out guards, malformed requests, locked account and root checks passed")
    password = secrets.token_urlsafe(24)
    run("chpasswd", input=f"{user}:{password}\n")
    failure = Path("/run/systemd/system/finn-shell.service.d/99-provision-qa.conf")
    failure.parent.mkdir(exist_ok=True)
    with failure.open("x") as stream:
        stream.write("[Service]\nRestart=no\nExecStartPre=/usr/bin/false\n")
    try:
        command("--login-user", user, expected=1)
        wait(test["signed_out"], "CLI provisioning left an incomplete session")
        assert run("systemctl", "show", "finn-shell", "-p", "Result", "--value").strip() == "exit-code"
        print("Forced CLI provisioning failure restored the greeter and removed login files")
    finally:
        failure.unlink()
        run("systemctl", "daemon-reload")
        subprocess.run(["systemctl", "reset-failed", "finn-shell"], check=False)
    run("loginctl", "enable-linger", user)
    command("--login-user", user, "--linger", "--no-restart")
    assert run("loginctl", "show-user", user, "-p", "Linger", "--value").strip() == "yes"
    assert marker.read_text() == f"{user}\n{pwd.getpwnam(user).pw_uid}\n"
    assert all(p.exists() for p in test["overrides"])
    assert all(not active(unit) for unit in test["units"])
    conditions(True)
    command("--login-user", "finn", expected=1)
    assert marker.read_text().splitlines()[0] == user
    print("Deferred provisioning published four overrides without starting a desktop")
    # Finish the deferred handoff using the same installed units as setup.
    run("systemctl", "daemon-reload")
    run("systemctl", "stop", "finn-greeter")
    run("systemctl", "start", *test["units"])
    assert all(active(unit) for unit in test["units"])
    assert executable("finn-session").samefile(staged[broker])
    command("--logout")
    wait(test["signed_out"], "deferred login cleanup failed")
    command("--login-user", user)
    conditions(True)
    assert all(active(unit) for unit in test["units"]) and not active("finn-greeter")
    assert run("loginctl", "show-user", user, "-p", "Linger", "--value").strip() == "no"
    assert executable("finn-session").samefile(staged[broker])
    command("--logout")
    wait(test["signed_out"], "immediate login cleanup failed")
    print("Immediate provisioning, linger retirement and logout passed")
    test["main"](authority)


def main():
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert Path("/run/finn-disposable-qa").is_file()
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert test["signed_out"]() and executable("finn-login-auth").samefile(authority)
    assert not os.path.lexists("/home/" + user)
    assert subprocess.run(["getent", "passwd", user], capture_output=True).returncode == 2
    start = run("systemctl", "show", "finn-session", "-p", "ExecStart", "--value")
    broker = Path(start.split("path=", 1)[1].split()[0])
    assert broker.name == "finn-session" and broker.is_absolute()
    targets = {authority: "finn-login-auth", setup: "finn-oobe-apply", broker: "finn-session-rs"}
    for path in targets:
        assert path.is_file() and not path.is_symlink() and path.stat().st_uid == 0
        assert not os.path.ismount(path)
    original = {p: hashlib.sha256(p.read_bytes()).digest() for p in targets}
    for unit in ("finn-login-auth", "finn-session", "finn-greeter"):
        assert not run("systemctl", "show", unit, "-p", "DropInPaths", "--value").strip()
    with tempfile.TemporaryDirectory(prefix="finn-activation-", dir="/run") as tmp:
        staged = {}
        mounted = []
        for path, binary in targets.items():
            staged[path] = Path(tmp) / binary
            run("install", "-m755", release / binary, staged[path])
        run("useradd", "-m", "-s", "/bin/bash", "-G", "finn", "-c", "FinnOS disposable QA", user)
        try:
            run("systemctl", "stop", "finn-greeter", "finn-login-auth")
            try:
                # Bind mounts leave the installed files intact even on power loss.
                for path, source in staged.items():
                    run("mount", "--bind", source, path)
                    mounted.append(path)
                    assert path.samefile(source)
                run("systemctl", "start", "finn-login-auth", "finn-greeter")
                assert executable("finn-login-auth").samefile(staged[authority])
                assert active("finn-greeter")
                run(setup, "--help")
                print("Release login, setup and broker mounted at installed paths; original units active")
                exercise(broker, staged)
            finally:
                if marker.exists() and marker.read_text().splitlines()[0] == user:
                    subprocess.run([authority, "--logout"], timeout=60)
                run("systemctl", "stop", "finn-greeter", "finn-login-auth", *test["units"])
                for path in reversed(mounted):
                    run("umount", path)
                run("systemctl", "start", "finn-login-auth", "finn-greeter")
                assert executable("finn-login-auth").samefile(authority)
                assert all(hashlib.sha256(p.read_bytes()).digest() == original[p] for p in targets)
                print("Restored all three installed binaries; original hashes verified")
            password = secrets.token_urlsafe(24)
            run("chpasswd", input=f"{user}:{password}\n")
            test["auth"](password, "OK logged-in")
            wait(lambda: not active("finn-greeter"), "original greeter did not stop")
            assert executable("finn-session").samefile(broker)
            command("--logout")
            wait(test["signed_out"], "original login service did not restore greeter")
            print("Original login authority and broker passed PAM login and logout after rollback")
        finally:
            if marker.exists() and marker.read_text().splitlines()[0] == user:
                command("--logout")
            run("loginctl", "disable-linger", user)
            run("userdel", "-r", user)
            run("systemctl", "restart", "finn-greeter")


if __name__ == "__main__":
    main()
