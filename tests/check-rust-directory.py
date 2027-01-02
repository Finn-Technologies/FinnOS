"""Destructive test: dedicated signed-out ARM64 QEMU guest without existing SSSD data."""
import grp
import os
from pathlib import Path
import pwd
import runpy
import secrets
import shutil
import string
import subprocess
import time

root = Path(__file__).resolve().parents[1]
login = runpy.run_path(str(root / "tests/check-rust-login.py"))
run, wait, active, shared = (login[k] for k in ("run", "wait", "active", "shared"))
qa = Path("/run/finn-dir-qa")
sssd = Path("/etc/sssd/sssd.conf")
policy = Path("/etc/pam.d/finn-login-directory")
nss = Path("/etc/nsswitch.conf")
override = Path("/run/systemd/system/finn-login-auth.service.d/99-directory-qa.conf")
failure = Path("/run/systemd/system/finn-shell.service.d/99-directory-qa.conf")
users = {"dirqa": 43001, "dirdenied": 43002, "dirwrong": 43003}
uri = "ldaps://127.0.0.1:16366"


def directory(passwords):
    # Bind only to loopback. Keep the ephemeral trust anchor private to SSSD.
    run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1,DNS:localhost",
        "-keyout", qa / "key", "-out", qa / "cert", stderr=subprocess.DEVNULL)
    db = qa / "data"
    db.mkdir(mode=0o700)
    config = qa / "slapd.conf"
    config.write_text(f"""include /etc/openldap/schema/core.schema
include /etc/openldap/schema/cosine.schema
include /etc/openldap/schema/nis.schema
include /etc/openldap/schema/inetorgperson.schema
pidfile {db}/pid
argsfile {db}/args
TLSCertificateFile {qa}/cert
TLSCertificateKeyFile {qa}/key
database mdb
suffix "dc=qa,dc=test"
directory {db}
access to attrs=userPassword by anonymous auth by * none
access to * by * read
""")
    ldif = "dn: dc=qa,dc=test\nobjectClass: domain\ndc: qa\n\n"
    for name, uid in users.items():
        hashed = run("slappasswd", "-T", "/dev/stdin", input=passwords[name]).strip()
        ldif += f"""dn: uid={name},dc=qa,dc=test
objectClass: inetOrgPerson
objectClass: posixAccount
cn: {name}
sn: QA
uid: {name}
uidNumber: {uid}
gidNumber: {uid}
homeDirectory: /home/{name}
loginShell: /bin/bash
userPassword: {hashed}

dn: cn={name},dc=qa,dc=test
objectClass: posixGroup
cn: {name}
gidNumber: {uid}

"""
    run("slapadd", "-f", config, input=ldif)
    run("chown", "-R", "ldap:ldap", db, qa / "key")
    start_ldap()
    configure_sssd()


def start_ldap():
    run("systemd-run", "--quiet", "--collect", "--unit=finn-qa-ldap", "--uid=ldap",
        "/usr/bin/slapd", "-d", "0", "-f", qa / "slapd.conf", "-h", uri)
    wait(lambda: subprocess.run(["ldapsearch", "-x", "-H", uri, "-b", "dc=qa,dc=test",
                                 "-s", "base", "dc"], env=dict(os.environ, LDAPTLS_CACERT=str(qa / "cert"),
                                 LDAPTLS_REQCERT="demand"), capture_output=True).returncode == 0,
         "TLS LDAP unavailable")


def configure_sssd():
    sssd.write_text(f"""[sssd]
domains = qa.test
services = nss, pam
[domain/qa.test]
id_provider = ldap
auth_provider = ldap
access_provider = simple
simple_allow_users = dirqa, dirwrong
ldap_uri = {uri}
ldap_search_base = dc=qa,dc=test
ldap_tls_cacert = {qa}/cert
ldap_tls_reqcert = demand
ldap_network_timeout = 2
offline_timeout = 3
offline_timeout_max = 6
offline_timeout_random_offset = 0
cache_credentials = false
enumerate = false
""")
    sssd.chmod(0o600)
    run("systemctl", "start", "sssd")
    updated = "".join(line.rstrip() + " sss\n" if line.startswith(("passwd:", "group:")) else line
                      for line in nss.read_text().splitlines(keepends=True))
    (qa / "nsswitch").write_text(updated)
    run("install", "-m644", qa / "nsswitch", nss)
    for name, uid in users.items():
        wait(lambda: subprocess.run(["getent", "-s", "sss", "passwd", name],
                                    capture_output=True).returncode == 0, "SSSD identity unavailable")
        assert pwd.getpwnam(name).pw_uid == uid and pwd.getpwuid(uid).pw_name == name
    print("Certificate-verified loopback LDAP and SSSD identities ready", flush=True)


def request(payload):
    return run("runuser", "-u", "greeter", "--", "python3", "-c",
               "import socket,sys; s=socket.socket(socket.AF_UNIX); s.settimeout(45); "
               "s.connect(sys.argv[1]); s.sendall(sys.stdin.buffer.read()); "
               "print(s.makefile().read().strip())", str(shared("kLoginSocketPath")), input=payload).strip()


def auth(name, secret, expected):
    reply = request(f"AUTH {name} {len(secret)}\n{secret}")
    assert reply == expected, (name, reply, expected)
    if expected != "OK logged-in":
        assert not login["marker"].exists()
    print(name, reply, flush=True)


def unlock(desktop, password, local=False):
    from evdev import UInput, ecodes

    def blocked():
        try:
            desktop.windows()
            return False
        except RuntimeError as error:
            if "Requires your unlocked FinnOS desktop" not in str(error):
                raise
            return True

    def submit(text):
        for key in [*(ecodes.ecodes["KEY_" + c.upper()] for c in text), ecodes.KEY_ENTER]:
            for value in (1, 0):
                keyboard.write(ecodes.EV_KEY, key, value)
                keyboard.syn()
                time.sleep(.015)

    def attempts():
        return run("journalctl", "-b", "-u", "finn-shell", "-o", "cat", "--no-pager").count(
            "pam_sss(finn-login-directory:auth): authentication ")

    with UInput(name="FinnOS disposable test keyboard") as keyboard:
        pid = run("systemctl", "show", "finn-shell", "-p", "MainPID", "--value").strip()
        assert Path(f"/proc/{pid}/exe").samefile(qa / "shell")
        assert (b"FINN_DIRECTORY_SESSION=" in Path(f"/proc/{pid}/environ").read_bytes()) != local
        time.sleep(1)
        desktop.windows()
        shared("kLockRequestPath").write_text("lock\n")
        wait(blocked, "MCP still accessible while locked")
        time.sleep(1)
        if local:
            submit(password)
            wait(lambda: not blocked(), "local unlock failed during LDAP outage")
            print("Local password unlocked the desktop while LDAP remained offline")
            return
        sssd_pid = run("systemctl", "show", "sssd", "-p", "MainPID", "--value")
        for secret, offline in (("incorrect", False), (password, True)):
            if offline:
                run("systemctl", "stop", "finn-qa-ldap")
            before = attempts()
            submit(secret)
            wait(lambda: attempts() > before, "no directory PAM attempt")
            time.sleep(3)
            assert blocked()
            print("Offline password refused" if offline else "Incorrect password refused", flush=True)
        start_ldap()
        wait(lambda: "Online status: Online" in run("sssctl", "domain-status", "qa.test", "--online",
                                                   env=dict(os.environ, LC_ALL="C")),
             "SSSD did not reconnect")
        assert sssd_pid == run("systemctl", "show", "sssd", "-p", "MainPID", "--value")
        submit(password)
        wait(lambda: not blocked(), "desktop remained locked after provider recovery")
        assert pid == run("systemctl", "show", "finn-shell", "-p", "MainPID", "--value").strip()
        assert any("calculator" in w["app"].lower() for w in desktop.windows())
        print("Directory unlock restored MCP and the original Calculator window", flush=True)


def exercise(passwords, local_password):
    run("install", "-m644", root / "vm/finn-login-directory.pam", policy)
    override.parent.mkdir(exist_ok=True)
    override.write_text(f"""[Service]
Environment=FINN_DIRECTORY_ACCOUNTS=dirqa:43001:43001,dirdenied:43002:43002,dirwrong:43004:43003
""")
    run("systemctl", "daemon-reload")
    run("systemctl", "restart", "finn-login-auth")
    run("systemctl", "restart", "finn-greeter")
    listing = request("LIST\n")
    assert "dirqa\tdirqa\t43001\tblue" in listing and "finn\t" in listing, listing
    assert request("CHPASS dirqa 3 8\noldabcdefgh") == "ERR auth-failed"
    print("Directory password changes refused; checking mismatched UID and provider denial")
    auth("dirwrong", passwords["dirwrong"], "ERR auth-failed")
    auth("dirdenied", passwords["dirdenied"], "ERR auth-failed")
    password = passwords["dirqa"]
    home = Path("/home/dirqa")
    print("Checking unsafe home and incorrect password")
    home.chmod(0o755)
    auth("dirqa", password, "ERR auth-failed")
    home.chmod(0o700)
    auth("dirqa", "incorrect", "ERR auth-failed")
    failure.parent.mkdir(exist_ok=True)
    failure.write_text("[Service]\nRestart=no\nExecStartPre=/usr/bin/false\n")
    try:
        auth("dirqa", password, "ERR session-start-failed")
        wait(login["signed_out"], "partial directory session after startup failure")
        print("Rollback removed login files and returned to greeter", flush=True)
    finally:
        failure.unlink()
        run("systemctl", "daemon-reload")
        subprocess.run(["systemctl", "reset-failed", "finn-shell"], check=False)
    auth("dirqa", password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "greeter still active")
    assert login["marker"].read_text() == "dirqa\n43001\n"
    def rejected(actor, payload):
        result = subprocess.run(["runuser", "-u", actor, "--", qa / "auth", "--unlock-directory"],
                                input=payload, text=True, timeout=15)
        assert result.returncode == 1
    rejected("localqa", password)
    for bad in ("", password + "\0", "x" * 513):
        rejected("dirqa", bad)
    home.chmod(0o755)
    try:
        rejected("dirqa", password)
    finally:
        home.chmod(0o700)
    print("Unlock rejected another UID, malformed secrets and changed home permissions")
    for unit in login["units"]:
        pid = run("systemctl", "show", unit, "-p", "MainPID", "--value").strip()
        assert Path(f"/proc/{pid}").stat().st_uid == 43001
        if unit == "finn-shell":
            groups = Path(f"/proc/{pid}/status").read_text().split("Groups:", 1)[1].splitlines()[0].split()
            assert str(grp.getgrnam("finn").gr_gid) in groups
    native = runpy.run_path(str(root / "tests/check-native-wayland.py"))
    # The login unit adds the display group for the session, not in LDAP.
    cmd = ["runuser", "-u", "dirqa", "-g", "dirqa", "-G", "finn", "--", "/usr/local/bin/finn-mcp"]
    with native["process"](cmd, os.environ.copy(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           text=True) as proc:
        desktop = native["Desktop"](proc, qa, 1)
        assert desktop.call("launch_app", id="calculator")[0]["text"] == "Launch accepted"
        wait(lambda: any("calculator" in w["app"].lower() and w["focused"]
                         for w in desktop.windows()), "Calculator did not receive focus")
        time.sleep(2)
        frame = desktop.screenshot()
        with Path("/run/finn-directory-qa.jpg").open("xb") as capture:
            capture.write(frame)
        print("UID 43001 owns all four services and focused Calculator; frame bytes:", len(frame))
        unlock(desktop, password)
        proc.stdin.close()
        proc.wait(timeout=10)
    broker = Path("/run/user/43001") / shared("kSessionDirectory") / shared("kSessionSocket")
    result = run("runuser", "-u", "dirqa", "--", "python3", "-c",
                 "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); "
                 "s.sendall(b'LOGOUT\\n'); print(s.recv(128).decode().strip())", str(broker))
    assert result.strip() == "OK logging out"
    wait(login["signed_out"], "logout did not restore greeter")
    print("Broker logout and greeter recovery verified", flush=True)
    run("systemctl", "stop", "finn-qa-ldap")
    assert request("LIST\n") == listing
    auth("dirqa", password, "ERR auth-failed")
    print("Offline listing preserved; uncached authentication refused")
    auth("localqa", local_password, "OK logged-in")
    wait(lambda: not active("finn-greeter"), "local greeter remained active")
    assert login["marker"].read_text() == f"localqa\n{pwd.getpwnam('localqa').pw_uid}\n"
    with native["process"](["runuser", "-u", "localqa", "--", "/usr/local/bin/finn-mcp"],
                           os.environ.copy(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           text=True) as proc:
        unlock(native["Desktop"](proc, qa, 1), local_password, local=True)
        proc.stdin.close()
        proc.wait(timeout=10)
    run(qa / "auth", "--logout")
    wait(login["signed_out"], "local logout failed")
    print("Local login and logout passed during directory outage")


def main():
    if not __debug__ or os.geteuid() or os.uname().machine != "aarch64":
        raise RuntimeError("root on disposable ARM64 guest required")
    assert Path("/run/finn-disposable-qa").is_file()
    assert run("systemd-detect-virt", "--vm").strip() in ("qemu", "kvm")
    assert active("finn-greeter") and not login["marker"].exists() and not active("finn-session")
    assert not any(active(u) for u in ("sssd", "slapd", "finn-qa-ldap"))
    assert not any(os.path.lexists(p) for p in (sssd, policy, override, failure, qa))
    assert not os.path.lexists("/home/localqa") and not os.path.lexists("/run/finn-directory-qa.jpg")
    assert subprocess.run(["getent", "passwd", "localqa"], capture_output=True).returncode == 2
    assert not any(Path("/etc/sssd/conf.d").iterdir())
    caches = [Path("/var/lib/sss/db"), Path("/var/lib/sss/mc")]
    assert not any(any(p.iterdir()) for p in caches)
    assert nss.is_file() and not nss.is_symlink() and " sss" not in nss.read_text()
    for name, uid in users.items():
        assert not os.path.lexists("/home/" + name)
        for db in ("passwd", "group"):
            for key in (name, str(uid)):
                assert subprocess.run(["getent", db, key], capture_output=True).returncode == 2
    qa.mkdir(mode=0o755)
    shutil.copy2(nss, qa / "original")
    passwords = {name: secrets.token_urlsafe(24) for name in users}
    passwords["dirqa"] = "".join(secrets.choice(string.ascii_lowercase) for _ in range(24))
    local_password = "".join(secrets.choice(string.ascii_lowercase) for _ in range(24))
    created_local = False
    homes = []
    mounted = []
    try:
        shell = Path(run("systemctl", "show", "finn-shell", "-p", "ExecStart", "--value")
                     .split("path=", 1)[1].split()[0])
        assert shell.is_absolute() and shell.name == "finn-shell"
        for target, source, name in ((shared("kLoginAuthBinPath"), "rust/target/debug/finn-login-auth", "auth"),
                                     (shell, "build/src/shell/finn-shell", "shell")):
            assert target.is_file() and not target.is_symlink() and not os.path.ismount(target)
            run("install", "-m755", root / source, qa / name)
            run("mount", "--bind", qa / name, target)
            mounted.append(target)
        run("useradd", "-m", "-s", "/bin/bash", "-G", "finn", "localqa")
        created_local = True
        run("chpasswd", input=f"localqa:{local_password}\n")
        for name, uid in users.items():
            path = Path("/home") / name
            path.mkdir(mode=0o700)
            homes.append(path)
            os.chown(path, uid, uid)
        directory(passwords)
        exercise(passwords, local_password)
    finally:
        if login["marker"].exists() and login["marker"].read_text().splitlines()[0] in ("dirqa", "localqa"):
            run(qa / "auth", "--logout")
        run("systemctl", "stop", "finn-greeter", "finn-login-auth")
        for target in reversed(mounted):
            run("umount", target)
        run("install", "-m644", qa / "original", nss)
        run("systemctl", "stop", "sssd")
        if active("finn-qa-ldap"):
            run("systemctl", "stop", "finn-qa-ldap")
        for path in (override, failure, policy, sssd):
            path.unlink(missing_ok=True)
        for path in homes:
            shutil.rmtree(path)
        if created_local:
            run("userdel", "-r", "localqa")
        for folder in caches:
            for item in folder.iterdir():
                if item.is_file():
                    item.unlink()
        shutil.rmtree(qa)
        run("systemctl", "daemon-reload")
        run("systemctl", "start", "finn-login-auth", "finn-greeter")
        print("Restored NSS and production greeter")


if __name__ == "__main__":
    main()
