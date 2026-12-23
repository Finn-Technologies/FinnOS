"""Prepare the installed system tree, independently of the boot manager."""

from __future__ import annotations

import shutil
import stat
import sys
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


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("expected an extracted root, kernel and installed initramfs configuration")
    try:
        prepare_image(*map(Path, sys.argv[1:]))
    except (OSError, ValueError) as exc:
        raise SystemExit(f"invalid slot image: {exc}") from exc
