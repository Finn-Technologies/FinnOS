#!/usr/bin/env python3
"""Validate an offline install profile and apply it inside the new root."""

import argparse
import configparser
import grp
import io
import os
from pathlib import Path
import pwd
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit
import uuid


class ProfileError(Exception):
    pass


LOCALES = {"de_DE.UTF-8", "de_AT.UTF-8", "de_CH.UTF-8", "en_US.UTF-8", "en_GB.UTF-8", "tr_TR.UTF-8"}
CONSOLE = {"de": "de", "us": "us", "gb": "uk", "tr": "trq", "ch": "de_CH-latin1"}
BOOL_SETTINGS = {"dark", "reduced_motion", "high_contrast", "screen_zoom_enabled", "tap_to_click",
                 "screen_reader"}
MAX_PROFILE = 65536
PRINTERS = Path("/etc/finn/printers.conf")
PRINTER_UNIT = "finn-setup-printers.service"


def private_file(path, limit):
    # Open once so a removable volume cannot swap the file after validation.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(fd)
        if not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.geteuid() or meta.st_mode & 0o077:
            raise ProfileError("use a private regular file owned by the installer user (mode 0600)")
        data = stream.read(limit + 1)
        if not data or len(data) > limit or b"\0" in data:
            raise ProfileError("empty, oversized or binary input")
        return data


def password_bytes(data):
    password = data.removesuffix(b"\n")
    if not 12 <= len(password) <= 256 or b":" in password or not password.decode().isprintable():
        raise ProfileError("the administrator password must be 12–256 UTF-8 bytes on one line, without ':'")
    return password


def check_printers(queues):
    seen = set()
    for name, uri in queues.items():
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,62}", name) or name.lower() in seen:
            raise ProfileError("expected unique IPP queue names")
        seen.add(name.lower())
        parsed = urlsplit(uri)
        if (not re.fullmatch(r"ipps?://[A-Za-z0-9.\[\]:-]+/[A-Za-z0-9._~%/-]+", uri)
                or not parsed.hostname or parsed.port == 0 or len(uri) > 1024):
            raise ProfileError("expected an ipp:// or ipps:// printer URI with a path and no credentials")


def shares(config):
    seen = set()
    for section in config.sections():
        if section in {"desktop", "settings", "wifi", "printers"}:
            continue
        match = re.fullmatch(r"(smb|nfs) ([A-Za-z0-9][A-Za-z0-9_-]{0,47})", section)
        if not match or match[2].lower() in seen:
            raise ProfileError("expected a unique [smb Name] or [nfs Name] section")
        protocol, name = match.groups()
        seen.add(name.lower())
        share = config[section]
        keys = {"server", "path", "access"}
        if protocol == "smb":
            keys.update({"username", "password"})
            if "local_group" in share:
                if not re.fullmatch(r"finn-share-[a-z][a-z0-9_-]{0,20}", share["local_group"]):
                    raise ProfileError("expected a dedicated local group such as finn-share-news")
                keys.add("local_group")
        if set(share) != keys or share["access"] not in ("ro", "rw"):
            raise ProfileError("invalid share keys or access mode")
        if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.-]{0,252}", share["server"]):
            raise ProfileError("expected a file server hostname or IPv4 address")
        parts = share["path"].split("/")
        if any(not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}", part) for part in parts):
            raise ProfileError("expected a relative export path without special characters")
        if protocol == "smb" and (len(parts) != 1 or not share["username"] or not share["password"]):
            raise ProfileError("SMB requires one share name and dedicated credentials")
        yield protocol, name, share


def parse(data):
    config = configparser.ConfigParser(interpolation=None, delimiters=("=",), empty_lines_in_values=False)
    config.optionxform = str
    config.read_string(data.decode("utf-8"))
    if config.defaults():
        raise ProfileError("profile defaults are not allowed")
    if any(not value.isprintable() for section in config.sections() for value in config[section].values()):
        raise ProfileError("values must be printable and fit on one line")
    desktop = dict(config["desktop"]) if "desktop" in config else {}
    if (set(desktop) != {"locale", "keyboard", "browser"} or desktop["locale"] not in LOCALES
            or desktop["keyboard"] not in CONSOLE
            or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]*\.desktop", desktop["browser"])):
        raise ProfileError("expected a supported locale, keyboard and browser desktop ID in [desktop]")
    settings = dict(config["settings"]) if "settings" in config else {}
    for key, value in settings.items():
        if key in BOOL_SETTINGS and value in ("0", "1"):
            continue
        if key == "accent" and re.fullmatch(r"#[A-Fa-f0-9]{6}", value):
            continue
        if key == "text_scale" and re.fullmatch(r"[0-2](\.\d{1,2})?", value) and 0.75 <= float(value) <= 2.5:
            continue
        raise ProfileError("unknown or invalid desktop setting")
    if "wifi" in config:
        wifi = config["wifi"]
        if (set(wifi) != {"ssid", "psk"} or not 1 <= len(wifi["ssid"].encode()) <= 32
                or not (re.fullmatch(r"[ -~]{8,63}", wifi["psk"]) or re.fullmatch(r"[a-fA-F0-9]{64}", wifi["psk"]))):
            raise ProfileError("expected a Wi-Fi SSID and a valid WPA personal passphrase")
    if "printers" in config:
        check_printers(config["printers"])
    list(shares(config))
    return config


def write(path, contents, mode=0o644, user=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        try:
            temp.write(contents.encode())
            temp.flush()
            if user:
                os.fchown(temp.fileno(), user.pw_uid, user.pw_gid)
            os.fchmod(temp.fileno(), mode)
            os.replace(temp.name, path)
        finally:
            Path(temp.name).unlink(missing_ok=True)


def network_profile(wifi):
    # NetworkManager accepts a byte list for SSIDs, including those that
    # resemble keyfile escapes or contain a literal semicolon.
    ssid = "".join(f"{byte};" for byte in wifi["ssid"].encode())
    psk = wifi["psk"].replace("\\", "\\\\")
    return (f"[connection]\nid=FinnOS Wi-Fi\nuuid={uuid.uuid4()}\ntype=wifi\nautoconnect=true\n\n"
            f"[wifi]\nmode=infrastructure\nssid={ssid}\n\n"
            f"[wifi-security]\nkey-mgmt=wpa-psk\npsk={psk}\n\n"
            "[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n")


def dispatcher_path(root, purpose):
    path = root / f"etc/NetworkManager/dispatcher.d/70-finn-{purpose}"
    if path.exists() or path.is_symlink():
        raise ProfileError(f"the {purpose} dispatcher already exists")
    return path


def write_dispatcher(path, units, pending=None):
    condition = f"[ -f {shlex.quote(str(pending))} ] || exit 0\n" if pending else ""
    write(path, """#!/bin/sh
case "$2" in
    up|vpn-up|dhcp4-change|dhcp6-change) ;;
    *) exit 0 ;;
esac
[ "$1" != lo ] || exit 0
""" + condition + "exec /usr/bin/systemctl --no-block start " + shlex.join(units) + "\n", 0o755)


def share_groups(mounts):
    return {share["local_group"] for _, _, share in mounts if "local_group" in share}


def configure_shares(root, config, user):
    mounts = list(shares(config))
    if not mounts:
        return
    fstab = root / "etc/fstab"
    current = fstab.read_text()
    used = {fields[1] for row in current.splitlines() if not row.lstrip().startswith("#")
            and len(fields := row.split()) > 1}
    targets = [f"/mnt/{name}" for _, name, _ in mounts]
    for target in targets:
        directory = root / target[1:]
        if target in used or directory.is_symlink() or directory.exists():
            raise ProfileError("the requested mount point already exists")
    dispatcher = dispatcher_path(root, "shares")
    groups = {}
    for name in sorted(share_groups(mounts)):
        # Never adopt an existing group with members or unrelated privileges.
        subprocess.run(["groupadd", "--system", name], check=True)
        entry = grp.getgrnam(name)
        if entry.gr_name != name or entry.gr_mem or not 0 < entry.gr_gid < 1000:
            raise ProfileError("expected a fresh, empty local system group")
        groups[name] = entry.gr_gid
    lines = []
    for (protocol, name, share), target in zip(mounts, targets):
        # Refuse local writes to a disconnected share's backing directory.
        (root / target[1:]).mkdir(parents=True, mode=0o700)
        options = (f"{share['access']},noauto,_netdev,nofail,nosuid,nodev,noexec,"
                   "x-systemd.mount-timeout=15s")
        if protocol == "smb":
            secret = f"/etc/finn/smb/{name}.credentials"
            write(root / secret[1:], f"username={share['username']}\npassword={share['password']}\n", 0o600)
            source = f"//{share['server']}/{share['path']}"
            # Keep the local allow-list effective even on POSIX-capable servers.
            group = share.get("local_group")
            gid = groups[group] if group else user.pw_gid
            options += (f",vers=3.1.1,seal,credentials={secret},uid={user.pw_uid},gid={gid},"
                        "nounix,forceuid,forcegid")
            options += ",file_mode=0660,dir_mode=0770" if group else ",file_mode=0600,dir_mode=0700"
            filesystem = "cifs"
        else:
            source = f"{share['server']}:/{share['path']}"
            options += ",vers=4,proto=tcp"
            filesystem = "nfs"
        lines.append(f"{source} {target} {filesystem} {options} 0 0\n")
    separator = "" if not current or current.endswith("\n") else "\n"
    write(fstab, current + separator + "".join(lines))
    # Enumerating volumes in Files activates autofs, blocking the UI on
    # unreachable servers. Queue mounts when NetworkManager has a connection.
    write_dispatcher(dispatcher, targets)


def home_template(root, config):
    # useradd copies this template into new local homes. Keep machine state,
    # private credentials and the administrator's personal settings out of it.
    skeleton = root / "etc/skel/.config/finn"
    for folder in (root / "etc", skeleton.parent.parent, skeleton.parent, skeleton):
        if folder.is_symlink() or (folder.exists() and not folder.is_dir()):
            raise ProfileError("unsafe managed home template")
    settings = dict(config["settings"]) if "settings" in config else {}
    settings.update(kb_layout=config["desktop"]["keyboard"], kb_variant="")
    defaults = "".join(f"{key}={value}\n" for key, value in settings.items() if value)
    template = skeleton / "settings"
    if template.is_symlink() or (template.exists() and (
            not template.is_file() or template.stat().st_size > MAX_PROFILE
            or template.read_bytes() != defaults.encode())):
        raise ProfileError("a different desktop template already exists")
    return template, defaults, settings.keys()


def configure_desktop(root, config, user):
    desktop = config["desktop"]
    layout = desktop["keyboard"]
    locale = desktop["locale"]
    template, preset, keys = home_template(root, config)
    home = root / "home/finn"
    preferences = home / ".config/finn"
    for folder in (home, preferences.parent, preferences):
        if folder.is_symlink():
            raise ProfileError("unsafe managed home directory")
        folder.mkdir(exist_ok=True)
        os.chown(folder, user.pw_uid, user.pw_gid)
    system = root / "var/lib/finn/settings"
    old = system.read_text().splitlines() if system.exists() else []
    merged = [line for line in old if line.partition("=")[0].strip() not in keys]
    text = "".join(line + "\n" for line in merged) + preset
    write(template, preset, 0o600)
    write(system, text)
    write(preferences / "settings", text, user=user)
    write(preferences / "locale.conf", f"LANG={locale}\n", user=user)
    write(root / "etc/locale.conf", f"LANG={locale}\n")
    write(root / "etc/vconsole.conf", f"KEYMAP={CONSOLE[layout]}\n")
    # Preserve existing associations for non-browser file types.
    mime = root / "etc/xdg/mimeapps.list"
    defaults = configparser.ConfigParser(interpolation=None, strict=False)
    defaults.optionxform = str
    defaults.read(mime)
    if "Default Applications" not in defaults:
        defaults.add_section("Default Applications")
    for kind in ("x-scheme-handler/http", "x-scheme-handler/https", "text/html", "application/xhtml+xml"):
        defaults["Default Applications"][kind] = desktop["browser"] + ";"
    out = io.StringIO()
    defaults.write(out, space_around_delimiters=False)
    write(mime, out.getvalue())
    if "wifi" in config:
        write(root / "etc/NetworkManager/system-connections/finn-wifi.nmconnection",
              network_profile(config["wifi"]), 0o600)


def save_queues(queues):
    write(PRINTERS, "".join(f"{k}={v}\n" for k, v in queues.items()))


def install_queues():
    queues = dict(row.split("=", 1) for row in PRINTERS.read_text().splitlines())
    check_printers(queues)
    pending = dict(queues)
    failure = None
    for name, uri in queues.items():
        try:
            subprocess.run(["lpadmin", "-h", "/run/cups/cups.sock", "-p", name, "-E", "-v", uri,
                            "-m", "everywhere", "-o", "printer-is-shared=false"], check=True, timeout=60)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            failure = error
            continue
        # Keep completed printers out of future retries, even if setup is interrupted.
        del pending[name]
        if pending:
            save_queues(pending)
    if failure:
        raise failure
    PRINTERS.unlink()


def printer_dispatcher(root):
    write_dispatcher(dispatcher_path(root, "printers"), [PRINTER_UNIT], PRINTERS)


def stage_printers(queues):
    # A machine may have booted offline before driverless discovery can run.
    printer_dispatcher(Path("/"))
    save_queues(queues)
    # A fresh machine ID causes systemd to reapply the default disable-all
    # preset even when the installer enabled the unit successfully.
    write(Path("/etc/systemd/system-preset/49-finn-managed.preset"), f"enable {PRINTER_UNIT}\n")
    write(Path("/etc/systemd/system") / PRINTER_UNIT, """[Unit]
Description=Configure managed IPP printers
Wants=network-online.target cups.service
After=network-online.target cups.service
ConditionPathExists=/etc/finn/printers.conf

[Service]
Type=exec
ExecStart=/usr/bin/python3 -I /usr/local/libexec/finn-provision printers
RuntimeMaxSec=5min
ProtectHome=yes
PrivateTmp=yes
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
""")
    subprocess.run(["systemctl", "enable", PRINTER_UNIT], check=True)


def package_command(staging):
    return ["pacman", "--config", str(staging / "local.conf"), "--noconfirm",
            "--gpgdir", "/etc/pacman.d/gnupg"]


def package_files(directory):
    return sorted(p for p in directory.iterdir() if re.fullmatch(
        r"[A-Za-z0-9_+@:.-]+\.pkg\.tar\.(?:zst|xz|gz)", p.name))


def prepare_packages(directory, image, staging):
    # Package signatures and dependencies must pass against this exact
    # image before the installer is allowed to touch the destination.
    if not image:
        raise ProfileError("use the mounted live filesystem with offline packages")
    archives = package_files(directory)
    if not archives:
        raise ProfileError("expected signed packages in the supplied directory")
    for archive in archives:
        for file in (archive, Path(str(archive) + ".sig")):
            if file.is_symlink() or not file.is_file():
                raise ProfileError("every local package requires a detached signature")
            shutil.copyfile(file, staging / file.name)
    write(staging / "local.conf", "[options]\nArchitecture = auto\nSigLevel = Required TrustedOnly\n"
          "LocalFileSigLevel = Required TrustedOnly\n")
    with tempfile.TemporaryDirectory(dir=staging) as tmp:
        shutil.copytree(Path(image) / "var/lib/pacman/local", Path(tmp) / "local")
        cmd = package_command(staging) + ["--dbpath", tmp, "--logfile", os.devnull]
        archives = package_files(staging)
        subprocess.run(cmd + ["-Uw", *archives], check=True)
        names = subprocess.check_output(cmd + ["-Up", "--print-format", "%n", *archives], text=True)
        return set(names.splitlines())


def check_image(root, config, packages=()):
    home_template(root, config)
    required = ["usr/bin/python3", "usr/bin/locale-gen", "usr/bin/chpasswd",
                "usr/local/bin/finn-greeter", "usr/local/libexec/finn-login-auth"]
    mounts = list(shares(config))
    printers = config.has_section("printers") and config["printers"]
    if "wifi" in config or mounts or printers:
        required.append("usr/lib/systemd/system/NetworkManager.service")
    if mounts or printers:
        required += ["usr/lib/systemd/system/NetworkManager-dispatcher.service", "usr/bin/systemctl"]
    if printers:
        dispatcher_path(root, "printers")
        required += ["usr/bin/lpadmin", "usr/lib/systemd/system/cups.service"]
    if mounts:
        dispatcher_path(root, "shares")
    groups = share_groups(mounts)
    if groups:
        required += ["usr/bin/groupadd", "etc/group"]
    if config.get("settings", "screen_reader", fallback="0") == "1":
        for package, path in (("orca", "usr/bin/orca"),
                              ("at-spi2-core", "usr/share/dbus-1/services/org.a11y.Bus.service"),
                              ("speech-dispatcher", "usr/bin/speech-dispatcher"),
                              ("espeak-ng", "usr/bin/espeak-ng")):
            if package not in packages:
                required.append(path)
    for protocol, _, _ in mounts:
        if protocol == "smb" and "cifs-utils" not in packages:
            required.append("usr/bin/mount.cifs")
        if protocol == "nfs" and "nfs-utils" not in packages:
            required.append("usr/bin/mount.nfs")
    for path in required:
        if not (root / path).is_file():
            raise ProfileError(f"installation image is missing {path}")
    if groups and any(row.partition(":")[0] in groups for row in (root / "etc/group").read_text().splitlines()):
        raise ProfileError("a requested share group already exists in the image")
    browser = config["desktop"]["browser"]
    for prefix in ("usr/local", "usr"):
        entry = root / prefix / "share/applications" / browser
        if entry.is_file():
            if any(line.startswith("MimeType=") and "x-scheme-handler/https" in line.split("=", 1)[1].split(";")
                   for line in entry.read_text().splitlines()):
                return
            break
    raise ProfileError("configured browser is absent or does not handle HTTPS")


def apply(config, password):
    if os.geteuid() or Path("/var/lib/finn/oobe_complete").exists():
        raise ProfileError("managed setup requires a fresh target as root")
    user = pwd.getpwnam("finn")
    if user.pw_uid < 1000 or user.pw_dir != "/home/finn":
        raise ProfileError("unexpected provisioning account")
    for unit in ("finn-greeter", "finn-login-auth"):
        if not (Path("/etc/systemd/system/graphical.target.wants") / (unit + ".service")).exists():
            raise ProfileError("the installed image requires the login service and greeter")
    check_image(Path("/"), config)
    printers = config.has_section("printers") and config["printers"]
    if "wifi" in config or any(shares(config)) or printers:
        subprocess.run(["systemctl", "enable", "NetworkManager.service"], check=True)
    if printers:
        stage_printers(config["printers"])
    locale = config["desktop"]["locale"]
    write(Path("/etc/locale.gen"), "".join(f"{loc} UTF-8\n" for loc in sorted({"en_US.UTF-8", locale})))
    subprocess.run(["locale-gen"], check=True)
    configure_desktop(Path("/"), config, user)
    configure_shares(Path("/"), config, user)
    subprocess.run(["chpasswd"], input=b"finn:" + password + b"\n", check=True)
    for filename in ("/etc/sudoers.d/finn-oobe", "/etc/polkit-1/rules.d/49-finn-oobe.rules",
                     "/var/lib/systemd/linger/finn"):
        Path(filename).unlink(missing_ok=True)
    write(Path("/var/lib/finn/primary_user"), "finn\n")
    write(Path("/home/finn/.config/finn/oobe_complete"), "done\n", user=user)
    write(Path("/var/lib/finn/oobe_complete"), "done\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("check", "prepare"):
        command = commands.add_parser(name)
        command.add_argument("profile", type=Path)
        command.add_argument("password_file", type=Path)
        command.add_argument("--image")
        command.add_argument("--source")
        command.add_argument("--packages")
        if name == "prepare":
            command.add_argument("output", type=Path)
    commands.add_parser("apply")
    commands.add_parser("printers")
    packages = commands.add_parser("install-packages")
    packages.add_argument("directory", type=Path)
    packages.add_argument("root", type=Path)
    args = parser.parse_args()
    if args.action == "install-packages":
        if not args.root.is_absolute() or args.root.resolve() == Path("/"):
            raise ProfileError("expected a mounted installation target")
        subprocess.run(package_command(args.directory) + ["--root", args.root, "-U",
                       *package_files(args.directory)], check=True)
    elif args.action == "apply":
        password = password_bytes(sys.stdin.buffer.readline(258))
        apply(parse(sys.stdin.buffer.read(MAX_PROFILE + 1)), password)
    elif args.action == "printers":
        install_queues()
    else:
        data = private_file(args.profile, MAX_PROFILE)
        password = password_bytes(private_file(args.password_file, 257))
        config = parse(data)
        for directory in (args.source, args.image):
            if directory and any(Path(directory).resolve() in p.resolve().parents
                                 for p in (args.profile, args.password_file)):
                raise ProfileError("keep private files outside the source tree and installation image")
        available = set()
        if args.packages:
            if args.action == "check":
                with tempfile.TemporaryDirectory() as tmp:
                    available = prepare_packages(Path(args.packages), args.image, Path(tmp))
            else:
                available = prepare_packages(Path(args.packages), args.image, args.output.parent)
        if args.image:
            check_image(Path(args.image), config, available)
        if args.action == "prepare":
            fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, "wb") as output:
                output.write(password + b"\n" + data)
        else:
            print("Managed install profile is valid.")


if __name__ == "__main__":
    try:
        main()
    except ProfileError as error:
        sys.exit(f"Managed install: {error}")
    except (configparser.Error, ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        # Input lines and child commands may contain credentials.
        sys.exit(f"Managed install failed ({type(error).__name__}).")
