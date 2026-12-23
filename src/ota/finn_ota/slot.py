"""Prepare the installed system tree, independently of the boot manager."""

from __future__ import annotations

import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import uuid
from contextlib import contextmanager
from pathlib import Path


def shared_data(mount: Path = Path("/data"), device: Path = Path("/dev/disk/by-partlabel/FINNOS_DATA")) -> Path | None:
    """An empty /data directory on the root partition cannot provide extra space."""
    try:
        target, part = mount.lstat(), device.stat()
        if (not stat.S_ISDIR(target.st_mode) or not mount.is_mount() or
                not stat.S_ISBLK(part.st_mode) or target.st_dev != part.st_rdev or
                target.st_uid != 0 or target.st_mode & 0o022):
            return None
    except OSError:
        return None
    return mount


def _path(root: Path, relative: str) -> Path:
    """Never follow the medium's links into the machine building the image."""
    path = root / relative
    if not path.is_relative_to(root) or path.parent.resolve() != path.parent:
        raise ValueError(f"unsafe directory in slot image: {relative}")
    return path


def _required(root: Path, relative: str) -> Path:
    path = _path(root, relative)
    if path.is_symlink() or not path.is_file() or not path.stat().st_size:
        raise ValueError(f"missing or empty slot file: {relative}")
    return path


def _remove(path: Path) -> None:
    if not path.is_symlink() and path.is_dir():
        shutil.rmtree(path)
    else:
        path.unlink(missing_ok=True)


def kernel_release(root: Path) -> str:
    modules = _path(root, "usr/lib/modules")
    versions = [] if modules.is_symlink() else [
        path.name for path in modules.iterdir()
        if not path.is_symlink() and (path / "modules.dep").is_file()
    ]
    if len(versions) != 1:
        raise ValueError("slot requires one matching kernel module tree")
    _required(root, f"usr/lib/modules/{versions[0]}/modules.dep")
    return versions[0]


def prepare_image(root: Path, kernel: Path, config: Path) -> None:
    root = root.resolve(strict=True)
    if root == Path("/") or not kernel.stat().st_size or not config.stat().st_size:
        raise ValueError("invalid slot image inputs")
    _required(root, "usr/local/bin/finn-update")
    _required(root, "usr/share/finn/version")
    kernel_release(root)
    bundled = _path(root, "opt/finnos/base/installed/etc/mkinitcpio.conf")
    if bundled.is_file() and not bundled.is_symlink():
        config = bundled
    # A live initramfs looks for the installation medium. Generate its
    # replacement on the device, where the storage drivers can be detected.
    for source, relative in ((config, "etc/mkinitcpio.conf"), (kernel, "boot/vmlinuz-linux")):
        dest = _path(root, relative)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.unlink(missing_ok=True)
        shutil.copyfile(source, dest)
        dest.chmod(0o644)
    for relative in (
        "boot/initramfs-linux.img", "boot/initramfs-linux-fallback.img",
        "root/.bash_profile", "root/.zprofile", "root/.hushlogin",
        "etc/issue", "etc/motd", "etc/machine-id", "etc/mkinitcpio.conf.d/archiso.conf",
        "etc/sudoers.d/finn-oobe", "etc/sudoers.d/20-finn-dev",
        "etc/polkit-1/rules.d/49-finn-oobe.rules", "var/lib/systemd/linger/finn",
        "etc/systemd/system/pacman-init.service",
        "etc/systemd/system/multi-user.target.wants/pacman-init.service",
        "etc/systemd/system/etc-pacman.d-gnupg.mount",
        "usr/local/bin/finn-install", "opt/finnos", "run/archiso",
    ):
        _remove(_path(root, relative))
    for tty in ("getty@tty1", "serial-getty@ttyS0", "serial-getty@ttyAMA0"):
        _remove(_path(root, f"etc/systemd/system/{tty}.service.d/autologin.conf"))
    for relative in ("var/cache/pacman/pkg", "tmp"):
        directory = _path(root, relative)
        if directory.is_dir() and not directory.is_symlink():
            for child in directory.iterdir():
                _remove(child)


def installed_fstab(table: str, root_uuid: str) -> tuple[str, bool]:
    """Repoint only the ext4 root. Preserve mount options and managed shares."""
    destination = f"UUID={uuid.UUID(root_uuid)}"
    mounts = {}
    lines = table.splitlines(keepends=True)
    for index, line in enumerate(lines):
        fields = line.partition("#")[0].split()
        if not fields:
            continue
        if len(fields) < 4:
            raise ValueError("invalid entry in installed fstab")
        mount = fields[1]
        if mount not in ("/", "/boot", "/data", "/home"):
            continue
        if mount in mounts:
            raise ValueError(f"ambiguous mount in installed fstab: {mount}")
        mounts[mount] = fields[2]
        if mount == "/":
            lines[index] = line.replace(fields[0], destination, 1)
    if any(mounts.get(path) != fs for path, fs in (("/", "ext4"), ("/boot", "vfat"), ("/data", "ext4"))):
        raise ValueError("expected A/B root, boot and data mounts in installed fstab")
    return "".join(lines), "/home" in mounts


def _copy(source: Path, root: Path, relative: str) -> None:
    src, dest = _path(source, relative), _path(root, relative)
    if src.exists() or src.is_symlink():
        dest.parent.mkdir(parents=True, exist_ok=True)
        _remove(dest)
        # Python's copytree drops uid/gid, including the private keyring's
        # ownership. Do not cross filesystem boundaries or follow links.
        subprocess.run(["cp", "-ax", "--", src, dest], check=True)


def _accounts(source: Path, root: Path) -> None:
    for name in ("passwd", "group", "shadow", "gshadow"):
        relative = f"etc/{name}"
        installed = _required(source, relative).read_bytes()
        current = installed.splitlines()
        shipped = _required(root, relative).read_bytes().splitlines()
        width = {"passwd": 7, "shadow": 9, "group": 4, "gshadow": 4}[name]
        if any(len(row.split(b":")) != width for row in current + shipped):
            raise ValueError(f"malformed account records in {relative}")
        records = {row.split(b":", 1)[0]: row.split(b":") for row in current}
        numeric = name in ("passwd", "group")
        ids = {row[2] for row in records.values()} if numeric else set()
        extra = []
        for row in shipped:
            fields = row.split(b":")
            if fields[0] in records:
                if numeric and fields[2] != records[fields[0]][2]:
                    raise ValueError(f"account ID changed in {relative}")
                continue
            if numeric and fields[2] in ids:
                raise ValueError(f"new account conflicts with a local ID in {relative}")
            extra.append(row)
        _copy(source, root, relative)
        if extra:
            with (root / relative).open("ab") as db:
                if not installed.endswith(b"\n"):
                    db.write(b"\n")
                db.write(b"\n".join(extra) + b"\n")
        _remove(root / (relative + "-"))


def _migrate_boot_health(root: Path) -> None:
    # Releases through 0.0.3 ran this at the greeter. With the login gate
    # that start is skipped, and the broker must trigger it after sign-in.
    name = "finn-boot-health.service"
    system = "etc/systemd/system"
    old = _path(root, f"{system}/graphical.target.wants/{name}")
    targets = (f"../{name}", f"/{system}/{name}")
    if not old.is_symlink() or os.readlink(old) not in targets:
        return
    unit = _path(root, f"{system}/{name}")
    if unit.is_symlink() or not unit.is_file() or "WantedBy=finn-session.service" not in unit.read_text().splitlines():
        return
    new = _path(root, f"{system}/finn-session.service.wants/{name}")
    if new.is_symlink() and os.readlink(new) not in targets:
        return
    if not new.is_symlink():
        new.parent.mkdir(parents=True, exist_ok=True)
        new.symlink_to(f"../{name}")
    old.unlink()


def _migrate_display_policy(source: Path, root: Path) -> None:
    # The standalone image builder runs this module without a package.
    from .version import SemVer

    template = "usr/local/share/finn/finn-display.sudoers"
    policy = _path(root, "etc/sudoers.d/finn-display")
    version = _path(source, "usr/share/finn/version")
    # The template marks releases where a missing rule can be a site choice.
    if (os.path.lexists(policy) or os.path.lexists(_path(source, template))
            or not os.path.lexists(_path(root, template)) or not version.exists()
            or SemVer.parse(_required(source, "usr/share/finn/version").read_text()) > SemVer(0, 0, 3)):
        return
    binary = _required(root, "usr/local/bin/finn-display")
    rule = _required(root, template)
    content = rule.read_bytes()
    if (not os.access(binary, os.X_OK) or
            any(p.stat().st_uid != root.stat().st_uid or p.stat().st_mode & 0o022 for p in (binary, rule)) or
            content != b"%finn ALL=(root) NOPASSWD: /usr/local/bin/finn-display --commit-reported\n"):
        raise ValueError("unexpected display policy in the update")
    policy.parent.mkdir(parents=True, exist_ok=True)
    with policy.open("xb") as out:
        os.fchmod(out.fileno(), 0o440)
        out.write(content)


def transfer_settings(source: Path, root: Path, root_uuid: str) -> bool:
    """Install machine state while keeping the release's binaries and units."""
    source, root = source.resolve(strict=True), root.resolve(strict=True)
    if source == root or root == Path("/"):
        raise ValueError("inactive root is required")
    fstab = _required(source, "etc/fstab")
    table, mounted_home = installed_fstab(fstab.read_text(), root_uuid)
    _required(source, "etc/machine-id")
    _accounts(source, root)
    for relative in (
        "etc/machine-id", "etc/hostname", "etc/hosts", "etc/localtime", "etc/adjtime",
        "etc/locale.conf", "etc/locale.gen", "etc/vconsole.conf", "etc/kernel/entry-token",
        "etc/subuid", "etc/subgid", "etc/sudoers", "etc/sudoers.d", "etc/skel",
        "etc/finn", "etc/NetworkManager", "etc/systemd/network", "etc/xdg/mimeapps.list",
        "etc/systemd/system-preset/49-finn-managed.preset",
        "etc/ssh", "etc/cups", "etc/pacman.conf", "etc/pacman.d", "etc/default/grub",
        "etc/grub.d", "var/lib/NetworkManager", "var/lib/bluetooth", "var/lib/iwd",
        "var/lib/fprint", "root/.ssh",
    ):
        _copy(source, root, relative)
    # Carry local enablement, masks and site units without replacing an
    # updated service with the version that was running before the update.
    for relative in ("etc/systemd/system", "var/lib/finn"):
        directory = _path(source, relative)
        if not directory.is_dir() or directory.is_symlink():
            continue
        dest = _path(root, relative)
        if dest.is_symlink():
            raise ValueError(f"unexpected link at {relative}")
        dest.mkdir(parents=True, exist_ok=True)
        shutil.copystat(directory, dest)
        if os.geteuid() == 0:
            os.chown(dest, directory.stat().st_uid, directory.stat().st_gid)
        for entry in directory.iterdir():
            if relative == "var/lib/finn":
                if entry.name == "ota":
                    continue
            elif entry.name in ("pacman-init.service", "etc-pacman.d-gnupg.mount") or (
                entry.is_file() and not entry.is_symlink() and (dest / entry.name).exists()
            ):
                continue
            _copy(source, root, f"{relative}/{entry.name}")
    _migrate_boot_health(root)
    _migrate_display_policy(source, root)
    for relative in ("usr/local/libexec/finn-provision", "usr/lib/systemd/system-preset/50-finnos-network.preset"):
        if not _path(root, relative).exists():
            _copy(source, root, relative)

    new_table = _path(root, "etc/fstab")
    new_table.unlink(missing_ok=True)
    new_table.write_text(table)
    new_table.chmod(stat.S_IMODE(fstab.stat().st_mode))
    for directory in ("home", "data", "dev", "sys", "proc", "run", "tmp"):
        path = _path(root, directory)
        if path.is_symlink():
            raise ValueError(f"unexpected mount point link: {directory}")
        path.mkdir(exist_ok=True)
    (root / "tmp").chmod(0o1777)
    # Recreate empty share mount points without touching remote servers.
    for mount in re.findall(r"^\s*[^#\s]+\s+(/mnt/[\w.-]+)\s+(?:nfs4?|cifs)\s", table, re.MULTILINE):
        if Path(mount).name not in ("mnt", ".."):
            _path(root, mount.lstrip("/")).mkdir(mode=0o700, parents=True, exist_ok=True)
    return mounted_home


def rebuild_initramfs(root: Path) -> None:
    root = root.resolve(strict=True)
    if root == Path("/"):
        raise ValueError("inactive root is required")
    release = kernel_release(root)
    _required(root, "boot/vmlinuz-linux")
    config = _required(root, "etc/mkinitcpio.conf")
    hooks = [line.partition("#")[0] for line in config.read_text().splitlines()]
    if any("archiso" in line for line in hooks) or (root / "etc/mkinitcpio.conf.d/archiso.conf").exists():
        raise ValueError("slot still uses the live installer initramfs")
    initrd = _path(root, "boot/initramfs-linux.img")
    initrd.unlink(missing_ok=True)
    for command in (["ldconfig"], ["locale-gen"], ["mkinitcpio", "-k", release, "-g", "/boot/initramfs-linux.img"]):
        process = subprocess.run(
            ["arch-chroot", "-r", root, *command],
            env={"PATH": "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"},
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False,
        )
        if process.returncode != 0:
            raise ValueError(f"failed to run {command[0]} on the inactive system (exit {process.returncode})")
    _required(root, "boot/initramfs-linux.img")


def _block(device: Path) -> int:
    info = device.stat()
    if not stat.S_ISBLK(info.st_mode):
        raise ValueError(f"expected a block device at {device}")
    return info.st_rdev


def _partition(label: str) -> Path:
    return Path("/dev/disk/by-partlabel") / label


def _disk(device_id: int) -> Path:
    partition = Path(f"/sys/dev/block/{os.major(device_id)}:{os.minor(device_id)}").resolve(strict=True)
    if not (partition / "partition").exists():
        raise ValueError("a system slot must be a partition")
    return partition.parent


def check_layout(active: str, target: str, name: str, boot: Path) -> None:
    """Require the running root, EFI system partition and both slots on one disk."""
    if name not in ("a", "b"):
        raise ValueError("invalid target slot")
    current = "b" if name == "a" else "a"
    a, b = _block(Path(active)), _block(Path(target))
    esp = _block(_partition("FINNOS_EFI"))
    data = shared_data()
    if data is None or not boot.is_mount() or boot.stat().st_dev != esp:
        raise ValueError("mount FINNOS_DATA and FINNOS_EFI before applying the update")
    if (a == b or a != Path("/").stat().st_dev or a != _block(_partition(f"FINNOS_{current.upper()}"))
            or b != _block(_partition(f"FINNOS_{name.upper()}"))):
        raise ValueError("the configured slots do not match the running system")
    devices = {a, b, esp, data.stat().st_dev}
    if len(devices) != 4 or len({_disk(device) for device in devices}) != 1:
        raise ValueError("the update partitions do not belong to the running disk")


@contextmanager
def _mounted(device: Path, *, readonly: bool = False):
    # Never recursively clean the mount point. A failed unmount must leave
    # the contents intact, especially when reading the previous system.
    directory = Path(tempfile.mkdtemp(prefix="finn-slot-", dir="/run"))
    options = "ro,noload,noexec,nosuid,nodev" if readonly else "rw,nosuid,nodev"
    try:
        subprocess.run(["mount", "-t", "ext4", "-o", options, "--", device, directory], check=True)
        try:
            if directory.stat().st_dev != _block(device):
                raise ValueError("unexpected device mounted as an update slot")
            yield directory
        finally:
            subprocess.run(["umount", "--", directory], check=True)
    finally:
        if not directory.is_mount():
            directory.rmdir()


def filesystem_id(device: Path, *, allow_blank: bool = False) -> str:
    result = subprocess.run(["blkid", "-p", "-s", "UUID", "-o", "value", device], check=False,
                            capture_output=True, text=True)
    if allow_blank and result.returncode == 2 and not result.stdout.strip():
        return str(uuid.uuid4())
    result.check_returncode()
    return str(uuid.UUID(result.stdout.strip()))


_HOME_MOUNT = "/data/home /home none bind,x-systemd.requires-mounts-for=/data 0 0\n"
_FALLBACK_HOME = """[Unit]
Description=Use shared home directories after migration
RequiresMountsFor=/data
ConditionPathExists=/data/home/.finn-home-ready

[Mount]
What=/data/home
Where=/home
Type=none
Options=bind
"""


def _copy_home(previous: Path, data: Path, previous_uuid: str) -> None:
    home = previous / "home"
    destination = data / "home"
    if (home.is_symlink() or not home.is_dir() or home.stat().st_uid != previous.stat().st_uid
            or home.stat().st_mode & 0o022):
        raise ValueError("expected a private system-owned /home on the previous slot")
    if destination.exists() or destination.is_symlink():
        raise ValueError("refusing to merge an existing /data/home")
    with tempfile.TemporaryDirectory(dir=data, prefix=".finn-home-") as work:
        staged = Path(work) / "home"
        subprocess.run(["cp", "-ax", "--", home, staged], check=True)
        with (staged / ".finn-home-ready").open("x") as marker:
            marker.write(previous_uuid + "\n")
        os.sync()
        staged.rename(destination)
        os.sync()


def import_home(previous: str, previous_uuid: str) -> None:
    """Run before login on the first trial boot, with the source offline."""
    data = shared_data()
    if previous not in ("a", "b") or data is None:
        raise ValueError("invalid source slot or missing data partition")
    previous_uuid = str(uuid.UUID(previous_uuid))
    device = _partition(f"FINNOS_{previous.upper()}").resolve(strict=True)
    active = Path("/").stat().st_dev
    if (_block(device) == active or _disk(_block(device)) != _disk(active)
            or _disk(data.stat().st_dev) != _disk(active) or filesystem_id(device) != previous_uuid):
        raise ValueError("previous system does not match the migration request")
    with _mounted(device, readonly=True) as root:
        _copy_home(root, data, previous_uuid)


def _install_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_symlink() or (path.exists() and path.read_text() != text):
        raise ValueError(f"existing local configuration at {path.name}")
    if not path.exists():
        with path.open("x") as out:
            out.write(text)
            os.fchmod(out.fileno(), 0o644)


def _prepare_home(source: Path, root: Path, previous: str, previous_uuid: str, mounted_home: bool) -> None:
    if mounted_home:
        if (source / "home").stat().st_dev == source.stat().st_dev:
            raise ValueError("mount the configured /home before updating")
        return
    home = source / "home"
    data_home = source / "data/home"
    if home.is_symlink() or data_home.is_symlink():
        raise ValueError("unexpected link at a home mount point")
    with (root / "etc/fstab").open("a") as table:
        table.write("\n" + _HOME_MOUNT)
    if data_home.exists():
        if not home.samefile(data_home):
            raise ValueError("existing /data/home does not match /home")
        return
    if home.stat().st_dev != source.stat().st_dev:
        raise ValueError("unrecognized /home mount")
    _required(root, "usr/local/bin/finn_ota/slot.py")
    # The previous system may be selected again, even before the first trial.
    # Only use the shared copy after the complete tree has been renamed.
    _install_text(_path(source, "etc/systemd/system/home.mount"), _FALLBACK_HOME)
    link = _path(source, "etc/systemd/system/local-fs.target.wants/home.mount")
    link.parent.mkdir(parents=True, exist_ok=True)
    if not link.is_symlink() or os.readlink(link) != "../home.mount":
        link.symlink_to("../home.mount")
    _install_text(_path(root, "etc/systemd/system/home.mount.d/finn-import.conf"),
                  "[Unit]\nRequires=finn-import-home.service\nAfter=finn-import-home.service\n")
    _install_text(_path(root, "etc/systemd/system/finn-import-home.service"), f"""[Unit]
Description=Copy existing home directories to the shared data partition
DefaultDependencies=no
After=data.mount systemd-remount-fs.service
Requires=data.mount
Before=home.mount
ConditionPathExists=!/data/home/.finn-home-ready

[Service]
Type=oneshot
TimeoutStartSec=infinity
ExecStart=/usr/bin/python3 -I /usr/local/bin/finn_ota/slot.py --import-home {previous} {previous_uuid}
""")


def _publish_kernel(root: Path, boot: Path, slot: str) -> None:
    dest = _path(boot, f"finnos/{slot}")
    if dest.is_symlink():
        raise ValueError("unexpected link at slot boot directory")
    dest.mkdir(parents=True, exist_ok=True)
    files = {"vmlinuz": "boot/vmlinuz-linux", "initramfs.img": "boot/initramfs-linux.img"}
    with tempfile.TemporaryDirectory(dir=dest) as work:
        for name, relative in files.items():
            src = _required(root, relative)
            tmp = Path(work) / name
            with src.open("rb") as kernel, tmp.open("xb") as out:
                shutil.copyfileobj(kernel, out, length=1024 * 1024)
                out.flush()
                os.fsync(out.fileno())
            if tmp.stat().st_size != src.stat().st_size:
                raise ValueError(f"incomplete boot file: {name}")
        for name in files:
            os.replace(Path(work) / name, dest / name)


def prepare_slot(active: str, target: str, slot: str, version: str, boot: Path, target_uuid: str) -> None:
    check_layout(active, target, slot, boot)
    device = Path(target).resolve(strict=True)
    # UUIDs in the installed system (including recovery entries) name the
    # original partitions, not the generic release image.
    previous_uuid = filesystem_id(Path(active))
    if target_uuid == previous_uuid:
        raise ValueError("the two slots have identical filesystem IDs")
    subprocess.run(["tune2fs", "-U", target_uuid, "-L", f"FINNOS_{slot.upper()}", device],
                   stdout=subprocess.DEVNULL, check=True)
    root_uuid = filesystem_id(device)
    if root_uuid != target_uuid:
        raise ValueError("could not restore the target filesystem UUID")
    with _mounted(device) as root:
        if _required(root, "usr/share/finn/version").read_text().strip() != version:
            raise ValueError("the installed version does not match the signed update")
        mounted_home = transfer_settings(Path("/"), root, root_uuid)
        rebuild_initramfs(root)
        _prepare_home(Path("/"), root, "a" if slot == "b" else "b", previous_uuid, mounted_home)
        _publish_kernel(root, boot, slot)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("expected an extracted root, kernel and installed initramfs configuration")
    try:
        if sys.argv[1] == "--import-home":
            import_home(sys.argv[2], sys.argv[3])
        else:
            prepare_image(*map(Path, sys.argv[1:]))
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        raise SystemExit(f"invalid slot image: {exc}") from exc
