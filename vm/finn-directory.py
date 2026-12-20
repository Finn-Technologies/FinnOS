#!/usr/bin/env python3
"""Enroll a limited set of existing SSSD identities in the FinnOS greeter."""

import argparse
import os
from pathlib import Path
import pwd
import re
import stat
import subprocess
import sys
import tempfile


DROPIN = Path("/etc/systemd/system/finn-login-auth.service.d/70-school-directory.conf")
PAM = Path("/etc/pam.d/finn-login-directory")
STACK = Path(__file__).with_name("finn-login-directory.pam")
HEADER = b"# Managed by finn-directory.py\n[Service]\nEnvironment=FINN_DIRECTORY_ACCOUNTS="


class EnrollmentError(Exception):
    pass


def valid_id(value):
    return 3000 <= value < 60000 or 65535 < value <= 2147483647


def identity(name):
    if not re.fullmatch("[a-z_][a-z0-9_-]{0,31}", name) or name in {"root", "greeter", "nobody", "finn"}:
        raise EnrollmentError("use short, lowercase directory names")
    # NSS can prefer a local record over a directory account with the same
    # name. Check both lookups against the provider's exact numeric IDs.
    provider = subprocess.run(["getent", "-s", "sss", "passwd", name], capture_output=True,
                              text=True, timeout=8)
    fields = provider.stdout.rstrip("\n").split(":")
    if provider.returncode or len(fields) != 7 or fields[0] != name:
        raise EnrollmentError(f"SSSD could not confirm {name}")
    try:
        user = pwd.getpwnam(name)
        reverse = pwd.getpwuid(user.pw_uid)
    except KeyError as exc:
        raise EnrollmentError(f"NSS could not confirm {name}") from exc
    if (user.pw_name != name or reverse.pw_name != name or
            fields[2:4] != [str(user.pw_uid), str(user.pw_gid)] or
            fields[5:] != [user.pw_dir, user.pw_shell] or not valid_id(user.pw_uid) or
            not valid_id(user.pw_gid) or user.pw_dir != f"/home/{name}" or
            user.pw_shell not in {"/bin/bash", "/bin/sh", "/bin/zsh"} or
            not os.access(user.pw_shell, os.X_OK)):
        raise EnrollmentError(f"unsupported identity, home or shell for {name}")
    return user


def plan(names, create_homes=False, session_kcm=False):
    if not 1 <= len(names) <= 128 or len(set(names)) != len(names):
        raise EnrollmentError("supply 1–128 unique account names")
    local = [row.split(":") for row in Path("/etc/passwd").read_text().splitlines()]
    groups = [row.split(":") for row in Path("/etc/group").read_text().splitlines()]
    entries, homes, seen = [], [], set()
    for name in names:
        user = identity(name)
        uid, gid = user.pw_uid, user.pw_gid
        if (uid in seen or any(row[0] == name or row[2] == str(uid) for row in local if len(row) >= 3)
                or any(row[2] == str(gid) for row in groups if len(row) >= 3)):
            raise EnrollmentError(f"conflicting account or group for {name}")
        seen.add(uid)
        home = Path(user.pw_dir)
        try:
            meta = home.lstat()
        except FileNotFoundError:
            if not create_homes:
                raise EnrollmentError(f"missing home for {name}, use --create-homes") from None
            homes.append(user)
        else:
            if (not stat.S_ISDIR(meta.st_mode) or meta.st_uid != uid or
                    stat.S_IMODE(meta.st_mode) != 0o700):
                raise EnrollmentError(f"expected a private 0700 home owned by {name}")
        entries.append(f"{name}:{uid}:{gid}")
    config = HEADER + ",".join(entries).encode("ascii") + b"\n"
    if session_kcm:
        config += b"Environment=FINN_DIRECTORY_KCM=1\n"
    return config, homes


def current(path):
    try:
        meta = path.lstat()
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(meta.st_mode) or meta.st_uid != 0 or meta.st_mode & 0o022:
        raise EnrollmentError(f"unsafe existing file at {path}")
    return path.read_bytes()


def save(path, data):
    if data is None:
        path.unlink(missing_ok=True)
        return
    path.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as file:
            file.write(data)
            os.fchmod(file.fileno(), 0o644)
        os.replace(tmp, path)
    finally:
        Path(tmp).unlink(missing_ok=True)


def reload_login():
    subprocess.run(["systemctl", "daemon-reload"], check=True)
    subprocess.run(["systemctl", "restart", "finn-login-auth"], check=True)
    subprocess.run(["systemctl", "try-restart", "finn-greeter"], check=True)


def apply(config, homes):
    if Path("/run/finn/login-user").exists():
        raise EnrollmentError("sign out before changing the roster")
    subprocess.run(["systemctl", "is-active", "--quiet", "finn-greeter"], check=True)
    old, stack = current(DROPIN), current(PAM)
    template = current(STACK)
    if template is None:
        raise EnrollmentError("missing directory PAM stack")
    if ((old is not None and not old.startswith(HEADER)) or
            (stack is not None and stack != template)):
        raise EnrollmentError("existing login configuration is managed separately")
    if config is None and old is None:
        return
    for user in homes:
        # Never adopt an existing directory, even when it appeared between
        # the plan and this step. Disabling login preserves student data.
        os.mkdir(user.pw_dir, 0o700)
        os.chown(user.pw_dir, user.pw_uid, user.pw_gid, follow_symlinks=False)
    try:
        if config is not None:
            save(PAM, template)
        save(DROPIN, config)
        reload_login()
        if config is None:
            save(PAM, None)
    except (OSError, subprocess.SubprocessError):
        save(PAM, stack)
        save(DROPIN, old)
        reload_login()
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("check", "enable", "disable"))
    parser.add_argument("names", nargs="*")
    parser.add_argument("--create-homes", action="store_true")
    parser.add_argument("--session-kcm", action="store_true",
                        help="clean up identifiable new SSSD KCM tickets at logout")
    args = parser.parse_intermixed_args()
    if os.geteuid() != 0:
        parser.error("run as root")
    try:
        if args.action == "disable":
            if args.names or args.create_homes or args.session_kcm:
                parser.error("disable takes no names or options")
            apply(None, [])
            print("School sign-in disabled. Home directories retained.")
            return
        if not Path("/usr/lib/security/pam_sss.so").is_file():
            raise EnrollmentError("install SSSD including the PAM provider")
        subprocess.run(["systemctl", "is-active", "--quiet", "sssd"], check=True)
        if args.session_kcm:
            subprocess.run(["systemctl", "is-active", "--quiet", "sssd-kcm.socket"], check=True)
            for tool in ("setpriv", "timeout", "klist", "kdestroy"):
                if not os.access("/usr/bin/" + tool, os.X_OK):
                    raise EnrollmentError(f"missing KCM helper {tool}")
        config, homes = plan(args.names, args.create_homes, args.session_kcm)
        print(f"Verified {len(args.names)} identities. {len(homes)} new home directories needed.")
        if args.action == "enable":
            apply(config, homes)
            print("Directory roster saved and the greeter refreshed.")
    except (EnrollmentError, OSError, subprocess.SubprocessError) as exc:
        print(f"Directory enrollment failed with {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
