"""Disposable ARM64 wizard fixture. Run as root over a separate SSH login."""
import os
from pathlib import Path
import pwd
import runpy
import shutil
import subprocess
import sys
import time

test = runpy.run_path(str(Path(__file__).with_name("check-rust-login.py")))
shared, run, active, wait = (test[k] for k in ("shared", "run", "active", "wait"))
root = Path(__file__).resolve().parents[1]
qa = Path("/root/finn-wizard-qa")
helper = shared("kOobeApplyHelperPath")
primary = shared("kPrimaryUserPath")
done = shared("kSystemOobeCompletePath")
marker = shared("kLoginMarkerPath")
sudoers = Path("/etc/sudoers.d")
dev = sudoers / "20-finn-dev"
rule = sudoers / "finn-oobe"
override = Path("/run/systemd/system/finn-login-auth.service.d/99-wizard.conf")
locale_dir = Path("/usr/lib/locale/en_GB.utf8")
user = "finnqa"
saved = [primary, done, shared("kSettingsPath"), helper, dev, sudoers / "10-wheel"]
saved += [Path("/etc") / key for key in ("hostname", "hosts", "locale.conf", "localtime",
                                         "timezone", "vconsole.conf")]


def start():
    assert active("finn-greeter") and not active("finn-session") and not marker.exists()
    assert primary.read_text().strip() == "finn" and done.is_file()
    assert not any(p.exists() for p in (rule, override, Path("/var/lib/systemd/linger/finn"),
                                        Path("/etc/polkit-1/rules.d/49-finn-oobe.rules")))
    assert run("passwd", "-S", "finn").split()[1] == "P"
    assert not Path("/home/finnqa").exists() and user not in [a.pw_name for a in pwd.getpwall()]
    assert pwd.getpwnam("finn").pw_uid == 1000
    qa.mkdir(mode=0o700)
    if not os.path.lexists(locale_dir):
        (qa / "missing-gb").touch()
    run("tar", "-cpf", qa / "files.tar", "-C", "/", *(str(p)[1:] for p in saved),
        "home/finn/.config/finn")
    (qa / "ready").touch()
    (qa / "since").write_text(str(int(time.time())))
    run("systemctl", "stop", "finn-greeter", "finn-login-auth")
    run("passwd", "-l", "finn")
    dev.unlink()
    run("install", "-m755", root / "rust/target/debug/finn-oobe-apply", helper)
    run("install", "-m755", root / "rust/target/debug/finn-login-auth", qa / "finn-login-auth")
    override.parent.mkdir(exist_ok=True)
    override.write_text(f"[Service]\nExecStart=\nExecStart={qa}/finn-login-auth\n")
    run("systemctl", "daemon-reload")
    run("systemctl", "start", "finn-login-auth")
    run("runuser", "-u", "finn", "--", "sudo", "-K")
    assert subprocess.run(["runuser", "-u", "finn", "--", "sudo", "-n", helper, "--help"],
                          capture_output=True).returncode != 0
    rule.write_text(f"finn ALL=(root) NOPASSWD: {helper}\n")
    rule.chmod(0o440)
    run("visudo", "-cq")
    run("runuser", "-u", "finn", "--", "sudo", "-n", "-l", helper)
    run("runuser", "-u", "finn", "--", "sudo", "-n", helper, "--help")
    print("Helper authorization denied before the setup rule; allowed with it")
    primary.unlink()
    done.unlink()
    run("runuser", "-u", "finn", "--", "rm", "-f",
        Path("/home/finn") / shared("kOobeCompleteRel"))
    run("loginctl", "enable-linger", "finn")
    run("systemctl", "start", "user@1000.service")
    run("systemctl", "start", "finn-session", "finn-shell", "finn-wallpaper")
    wait(lambda: subprocess.run(["pgrep", "-u", "finn", "-x", "finn-oobe"],
                               capture_output=True).returncode == 0, "wizard missing")
    print("Installed wizard launched by bootstrap shell")


def verify():
    assert (qa / "ready").is_file()
    uid = pwd.getpwnam(user).pw_uid
    assert marker.read_text() == f"{user}\n{uid}\n"
    assert primary.read_text().strip() == user and done.is_file()
    assert "wheel" in run("id", "-Gn", user).split()
    assert run("passwd", "-S", user).split()[1] == "P"
    assert not active("finn-greeter") and not rule.exists() and not dev.exists()
    assert subprocess.run(["runuser", "-u", "finn", "--", "sudo", "-n", helper, "--help"],
                          capture_output=True).returncode != 0
    since = (qa / "since").read_text()
    journal = run("journalctl", "-b", "-t", "sudo", "--since", "@" + since, "--no-pager")
    calls = [line for line in journal.splitlines()
             if "finn :" in line and line.endswith(f"USER=root ; COMMAND={helper}")]
    assert calls, "No setup invocation by the wizard user"
    print("Authorized wizard invocations:", len(calls), "Setup rule retired")
    for unit in test["units"]:
        pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
        assert Path(f"/proc/{pid}").stat().st_uid == uid
    assert "en_GB.utf8" in run("locale", "-a").splitlines()
    assert Path("/etc/locale.conf").read_text().strip() == "LANG=en_GB.UTF-8"
    print("Administrator owns all four services; English (UK) installed")
    native = runpy.run_path(str(root / "tests/check-native-wayland.py"))
    cmd = ["runuser", "-u", user, "--", "/usr/local/bin/finn-mcp"]
    with native["process"](cmd, os.environ.copy(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           text=True) as proc:
        desktop = native["Desktop"](proc, qa, 1)
        assert desktop.call("launch_app", id="calculator")[0]["text"] == "Launch accepted"
        wait(lambda: any("calculator" in w["app"].lower() and w["focused"]
                         for w in desktop.windows()), "Calculator did not receive focus")
        time.sleep(1)
        frame = desktop.screenshot()
        (qa / "desktop.jpg").write_bytes(frame)
        print("Calculator launched and focused; MCP frame:", len(frame), "bytes")
        proc.stdin.close()
        proc.wait(timeout=10)


def restore():
    assert (qa / "ready").is_file()
    if marker.exists():
        assert marker.read_text().splitlines()[0] == user
        run(qa / "finn-login-auth", "--logout")
    run("systemctl", "stop", "finn-shell", "finn-session", "finn-wallpaper",
        "finn-greeter", "finn-login-auth")
    run("loginctl", "disable-linger", "finn")
    run("systemctl", "stop", "user@1000.service")
    for path in (override, rule):
        path.unlink(missing_ok=True)
    if user in [a.pw_name for a in pwd.getpwall()]:
        assert primary.read_text().strip() == user
        run("userdel", "-r", user)
    run("tar", "-xpf", qa / "files.tar", "-C", "/")
    if (qa / "missing-gb").exists() and locale_dir.is_dir():
        shutil.rmtree(locale_dir)
    if run("passwd", "-S", "finn").split()[1] == "L":
        run("passwd", "-u", "finn")
    run("visudo", "-cq")
    run("systemctl", "daemon-reload")
    run("systemctl", "start", "finn-login-auth", "finn-greeter")
    assert active("finn-greeter") and primary.read_text().strip() == "finn"
    for item in ("ready", "files.tar", "finn-login-auth", "desktop.jpg", "since", "missing-gb"):
        (qa / item).unlink(missing_ok=True)
    qa.rmdir()
    print("Production helper, authority, bootstrap account and greeter restored")


if __name__ == "__main__":
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert Path("/run/finn-disposable-qa").is_file()
    if sys.argv[1:] == ["start"]:
        start()
    elif sys.argv[1:] == ["verify"]:
        verify()
    elif sys.argv[1:] == ["restore"]:
        restore()
    else:
        raise SystemExit("Expected start, verify or restore")
