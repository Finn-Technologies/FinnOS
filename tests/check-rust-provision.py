"""Destructive integration check for a signed-out, disposable FinnOS QEMU guest."""
import base64
import json
import os
from pathlib import Path
import pwd
import runpy
import secrets
import signal
import subprocess
import sys
import time

login = runpy.run_path(str(Path(__file__).with_name("check-rust-login.py")))
shared, run, auth = (login[key] for key in ("shared", "run", "auth"))
name = login["name"]
done = shared("kSystemOobeCompletePath")
primary = shared("kPrimaryUserPath")
settings = shared("kSettingsPath")
marker = login["marker"]
qa = Path("/run/finn-qa")
helper = qa / "finn-oobe-apply"
home = Path("/home") / name
files = [done, primary, settings, Path("/etc/sudoers.d/10-wheel")]
files += [Path("/etc") / key for key in ("hostname", "hosts", "locale.conf", "localtime",
                                         "timezone", "vconsole.conf")]


def absent():
    try:
        pwd.getpwnam(name)
    except KeyError:
        return not home.exists()
    return False


def snapshot():
    return [(p.lstat().st_ino, p.readlink() if p.is_symlink() else p.read_bytes())
            if os.path.lexists(p) else None for p in files]


def main(mode):
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert Path("/run/finn-disposable-qa").is_file() and absent()
    assert not marker.exists() and login["active"]("finn-greeter")
    assert not login["active"]("finn-session")
    pid = run("systemctl", "show", "finn-login-auth", "-p", "MainPID", "--value").strip()
    assert Path(f"/proc/{pid}/exe").resolve() == qa / "finn-login-auth"
    assert primary.read_text().strip() == "finn" and done.is_file()
    assert run("passwd", "-S", "finn").split()[1] == "P"
    rules = [Path("/etc/sudoers.d/finn-oobe"), Path("/etc/polkit-1/rules.d/49-finn-oobe.rules")]
    assert not any(os.path.lexists(p) for p in rules)
    graphical = mode in ("--graphical", "--recover")
    dropin = Path("/run/systemd/system/finn-shell.service.d/99-setup-qa.conf")
    assert not dropin.exists() and not Path("/var/lib/systemd/linger/finn").exists()
    original = snapshot()
    backups = []
    password = secrets.token_urlsafe(24)
    record = (f"username={name}\npassword={password}\nfull_name=FinnOS disposable QA\n"
              "timezone=Etc/UTC\nlocale=en_US.UTF-8\nhostname=finnqa\nkb_layout=us\n"
              "avatar_color=blue\ndark=1\nscreen_zoom_enabled=1\n")

    def reject(data, *args, prefix=()):
        p = subprocess.run([*prefix, helper, *args], input=data, text=True,
                           capture_output=True, timeout=30)
        assert p.returncode == 1 and (args or "finn-oobe-apply:" in p.stderr)
        assert password not in p.stderr + p.stdout
        return p.stderr

    try:
        for path in files:
            copy = path.with_name(".finn-qa-" + path.name)
            os.link(path, copy, follow_symlinks=False)
            backups.append((path, copy))
        primary.unlink()
        done.unlink()
        assert "lock bootstrap account first" in reject(record)
        assert absent()
        run("passwd", "-l", "finn")
        for rule, comment in zip(rules, ("# disposable setup", "// disposable setup")):
            with rule.open("x") as stream:
                stream.write(comment + "\n")
            rule.chmod(0o440)
        before = snapshot()
        run(helper, "--help")
        reject(record, "--unknown")
        for bad in ("", "username=finnqa\n", "password=not-enough\n", record + "username=bad\n",
                    record + "password=other\n", record.replace(name, "root"),
                    record.replace("Etc/UTC", "../etc"), record.replace(password, "short")):
            reject(bad)
        assert absent() and snapshot() == before
        assert all(p.is_file() for p in rules)
        print("Help and nine invalid requests left setup unchanged", flush=True)
        # A private read-only mount fails the wheel policy write after useradd
        # and primary_user publication, without changing sudo for the SSH user.
        error = reject(record, prefix=["unshare", "--mount", "--propagation", "private",
                       "sh", "-ec", "mount --bind /etc/sudoers.d /etc/sudoers.d\n"
                       "mount -o remount,bind,ro /etc/sudoers.d\nexec \"$0\""])
        assert "os error 30" in error and "cleanup requires" not in error, error
        assert absent() and snapshot() == before
        assert all(p.is_file() for p in rules)
        print("Read-only sudo policy triggered rollback: user and home gone, original inodes restored", flush=True)
        if graphical:
            run("systemctl", "stop", "finn-greeter")
            run("loginctl", "enable-linger", "finn")
            run("systemctl", "start", "user@1000.service")
            dropin.parent.mkdir(exist_ok=True)
            dropin.write_text("[Service]\nEnvironment=FINN_OOBE_FORCE=1\n")
            run("systemctl", "daemon-reload")
            run("systemctl", "start", "finn-session", "finn-shell", "finn-wallpaper")

            def setup_running():
                return subprocess.run(["pgrep", "-u", "finn", "-x", "finn-oobe"],
                                      stdout=subprocess.DEVNULL).returncode == 0

            login["wait"](setup_running, "bootstrap shell did not launch setup")
            print("Graphical setup running under bootstrap account", flush=True)
            dropin.unlink()
            if mode == "--recover":
                dropin.write_text("[Service]\nRestart=no\nExecStartPre=/usr/bin/false\n")
            run("systemctl", "daemon-reload")
            # Match the real setup caller's lifetime. Stopping the old shell
            # must kill this child without taking down the handoff service.
            group = run("systemctl", "show", "finn-shell", "-p", "ControlGroup", "--value").strip()
            assert group == "/system.slice/finn-shell.service"
            child = subprocess.run(["sh", "-ec", 'echo $$ > "$1"; exec "$2"', "setup",
                                    f"/sys/fs/cgroup{group}/cgroup.procs", helper],
                                   input=record, text=True, timeout=60)
            assert child.returncode in (-signal.SIGTERM, -signal.SIGKILL), child.returncode
            login["wait"](lambda: not login["active"]("finn-oobe-handoff"),
                          "handoff service did not finish")
            print("Bootstrap caller stopped; independent handoff service finished")
        if mode == "--recover":
            login["wait"](login["signed_out"], "failed handoff did not recover to greeter")
            assert done.exists() and primary.read_text().strip() == name
            print("Injected shell failure restored greeter and retained administrator")
            dropin.unlink()
            run("systemctl", "daemon-reload")
            run("systemctl", "reset-failed", "finn-shell")
        elif not graphical:
            run(helper, input=record)
        if graphical:
            assert not setup_running() and not Path("/var/lib/systemd/linger/finn").exists()
        user = pwd.getpwnam(name)
        assert "wheel" in run("id", "-Gn", name).split()
        assert not any(p.exists() for p in rules)
        assert run("passwd", "-S", "finn").split()[1] == "L"
        assert run("passwd", "-S", name).split()[1] == "P"
        assert "(ALL : ALL) ALL" in run("sudo", "-l", "-U", name)
        print("Wheel policy active, setup rules retired, bootstrap remains locked")
        assert primary.read_text() == name + "\n" and done.read_text() == "done\n"
        assert (home / shared("kUserSettingsRel")).read_bytes() == settings.read_bytes()
        assert "dark=1\n" in settings.read_text() and password not in settings.read_text()
        assert (home / shared("kOobeCompleteRel")).stat().st_uid == user.pw_uid
        assert Path("/etc/localtime").readlink() == Path("/usr/share/zoneinfo/Etc/UTC")
        assert Path("/etc/hostname").read_text() == "finnqa\n"
        reject(record.replace(password, secrets.token_urlsafe(24)))
        print("New administrator, settings, timezone and one-shot guard verified", flush=True)
        if mode != "--graphical":
            auth("invalid", "ERR auth-failed")
            auth(password, "OK logged-in")
        else:
            assert not login["active"]("finn-greeter")
            print("Automatic handoff completed without another sign-in")
        assert marker.read_text() == f"{name}\n{user.pw_uid}\n"
        for unit in login["units"]:
            pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
            assert Path(f"/proc/{pid}").stat().st_uid == user.pw_uid
        print("Runtime, broker, shell and wallpaper owned by the administrator")
        rpc = [{"id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05",
                "capabilities": {}, "clientInfo": {"name": "setup", "version": "1"}}},
               {"method": "notifications/initialized"},
               {"id": 2, "method": "tools/call", "params": {"name": "desktop_state", "arguments": {}}}]
        def call(tool, **args):
            rpc[-1]["params"] = {"name": tool, "arguments": args}
            response = run("runuser", "-u", name, "--", "/usr/local/bin/finn-mcp",
                           input="".join(json.dumps(dict(item, jsonrpc="2.0")) + "\n" for item in rpc))
            result = json.loads(response.splitlines()[-1])["result"]
            assert not result.get("isError"), result
            return result["content"]

        state = json.loads(call("desktop_state")[0]["text"])
        assert state["width"] > 0 and state["height"] > 0
        print("MCP desktop:", state)
        if graphical:
            assert call("launch_app", id="calculator")[0]["text"] == "Launch accepted"
            login["wait"](lambda: any("calculator" in w["app"].lower() and w["focused"]
                                      for w in json.loads(call("desktop_state")[0]["text"])["windows"]),
                          "administrator could not launch and focus Calculator")
            print("Administrator launched and focused Calculator")
            # Allow the shell's first frame and window opening transition to finish.
            time.sleep(3)
            content = call("screenshot", maxWidth=1280)
            frame = base64.b64decode(next(c["data"] for c in content if c["type"] == "image"), validate=True)
            assert frame.startswith(b"\xff\xd8") and frame.endswith(b"\xff\xd9")
            (qa / f"{mode[2:]}.jpg").write_bytes(frame)
            print("MCP desktop frame:", len(frame), "bytes")
    finally:
        for rule in rules:
            rule.unlink(missing_ok=True)
        if marker.exists() and marker.read_text().splitlines()[0] == name:
            run(qa / "finn-login-auth", "--logout")
        if graphical:
            dropin.unlink(missing_ok=True)
            run("systemctl", "daemon-reload")
            run("systemctl", "stop", "finn-shell", "finn-session", "finn-wallpaper")
            run("loginctl", "disable-linger", "finn")
            run("systemctl", "stop", "user@1000.service")
        for path, copy in reversed(backups):
            os.replace(copy, path)
            copy.unlink(missing_ok=True)
        if run("passwd", "-S", "finn").split()[1] == "L":
            run("passwd", "-u", "finn")
        if not absent() and pwd.getpwnam(name).pw_gecos == "FinnOS disposable QA":
            run("userdel", "-r", name)
        run("systemctl", "restart", "finn-greeter")
        assert snapshot() == original and absent() and not marker.exists()
        print("Original guest configuration restored")


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--graphical"], ["--recover"]):
        raise SystemExit("Expected --graphical, --recover or no argument")
    main(sys.argv[1] if len(sys.argv) > 1 else "")
