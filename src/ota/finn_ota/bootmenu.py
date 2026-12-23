"""The GRUB A/B menu, carried by the updater.

An installed machine's /boot/grub/grub.cfg is generated once, at install
time, and lives on the ESP. Replacing a root slot does not touch it, so an
update that only wrote FINNOS_B would boot the old menu -- which is how a
machine stays on the old version after a successful apply.

The updater therefore carries the menu it needs, installs it as the tree
template and the /etc/grub.d drop-in, and regenerates grub.cfg on the ESP.
The template text here is the same text as ota/grub-ab.cfg; a test keeps the
two in step.
"""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
import tempfile
from pathlib import Path
from typing import Optional

# One entry, "FinnOS Linux", boots whatever slot is active (or pending, while
# a trial boot is in flight). The per-slot entries exist for watching an
# update from Recovery Mode and are hidden unless finn_show_slots=1.
MENU_CFG = """\
# FinnOS A/B boot menu, installed by finn-update.
#
# Variables persisted in /boot/grub/grubenv:
#   finn_active_slot   = a | b        (last committed known-good slot)
#   finn_pending_slot  = "" | a | b   (trial slot armed by finn-update apply)
#   finn_tries_left    = 0..3         (remaining trial boot attempts)
#   finn_show_slots    = 0 | 1        (1 exposes the per-slot entries)

# GRUB locates the environment next to the menu. A constructed drive
# path can miss that block when the firmware changes the disk order.
load_env

if [ "$finn_active_slot" != "b" ]; then
    set finn_active_slot="a"
fi
set finn_boot_slot="$finn_active_slot"
set finnos_trial=""

if [ -n "$finn_pending_slot" ]; then
    if [ "$finn_tries_left" = "3" ]; then
        set finn_tries_left="2"
    elif [ "$finn_tries_left" = "2" ]; then
        set finn_tries_left="1"
    elif [ "$finn_tries_left" = "1" ]; then
        set finn_tries_left="0"
    else
        set finn_pending_slot=""
        set finn_tries_left="0"
        set finn_show_slots="0"
        save_env finn_pending_slot finn_tries_left finn_show_slots
    fi
    # If the firmware cannot persist the decrement, another trial could
    # loop forever. Leave the known-good system selected in that case.
    if [ "$finn_pending_slot" = "a" -o "$finn_pending_slot" = "b" ]; then
        if save_env finn_tries_left; then
            set finn_boot_slot="$finn_pending_slot"
            set finnos_trial="finn.tries_left=$finn_tries_left"
        fi
    fi
fi

set finnos_uart=""
set finnos_console=""
if [ "$finn_serial" = "ttyS0" -o "$finn_serial" = "ttyAMA0" ]; then
    set finnos_uart="console=$finn_serial,115200"
    set finnos_console="console=tty0"
fi
# Each root must boot the kernel and initramfs prepared for its modules.
if [ "$finn_boot_slot" = "b" ]; then
    set finnos_root_slot="FINNOS_B"
    set finnos_kernel_dir="/finnos/b"
    set finnos_slot_letter="b"
else
    set finnos_root_slot="FINNOS_A"
    set finnos_kernel_dir="/finnos/a"
    set finnos_slot_letter="a"
fi

menuentry "FinnOS Linux" --id finnos-active {
    search --no-floppy --label --set=root FINNOS_EFI
    linux $finnos_kernel_dir/vmlinuz root=PARTLABEL=$finnos_root_slot rw finn.slot=$finnos_slot_letter quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3 $finnos_uart $finnos_console $finnos_trial
    initrd $finnos_kernel_dir/initramfs.img
}

# Entry zero follows finn_boot_slot even on firmware that ignores menu IDs.
if [ "$finn_show_slots" = "1" ]; then
    menuentry "FinnOS (Slot A)" --id finnos-slot-a {
        search --no-floppy --label --set=root FINNOS_EFI
        linux /finnos/a/vmlinuz root=PARTLABEL=FINNOS_A rw finn.slot=a quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3 $finnos_uart $finnos_console
        initrd /finnos/a/initramfs.img
    }

    menuentry "FinnOS (Slot B)" --id finnos-slot-b {
        search --no-floppy --label --set=root FINNOS_EFI
        linux /finnos/b/vmlinuz root=PARTLABEL=FINNOS_B rw finn.slot=b quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3 $finnos_uart $finnos_console
        initrd /finnos/b/initramfs.img
    }
fi
"""

_DROP_IN = """\
#!/bin/sh
cat /usr/share/finn/ota/grub-ab.cfg
"""


def _write(path: str, text: str, mode: int) -> None:
    directory = Path(path).parent
    directory.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        file = Path(tmp) / "drop-in"
        with file.open("x", encoding="utf-8") as f:
            f.write(text)
            os.fchmod(f.fileno(), mode)
            f.flush()
            os.fsync(f.fileno())
        os.replace(file, path)


def _regenerate(mkconfig: str, directory: Path) -> bool:
    # A tool may succeed while omitting our drop-in. Never publish that
    # output over the last working configuration on the shared ESP.
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        generated = Path(tmp) / "grub.cfg"
        proc = subprocess.run([mkconfig, "-o", str(generated)], capture_output=True, check=False)
        if proc.returncode or not generated.is_file():
            return False
        with generated.open("rb") as f:
            if MENU_CFG.strip().encode() not in f.read():
                return False
            os.fsync(f.fileno())
        os.replace(generated, directory / "grub.cfg")
        return True


def install_menu(
    boot_dir: str = "/boot",
    grub_mkconfig_bin: str = "grub-mkconfig",
) -> bool:
    """Install this menu and regenerate grub.cfg on the ESP.

    The caller may arm a trial only after the installed menu is ready.
    Never modify system drop-ins when working on a separate test tree.
    """
    # The A/B installer mounts the shared ESP at /boot. Changing the host
    # drop-ins for a separate staging tree would affect its next upgrade.
    if (os.path.normpath(boot_dir) != "/boot"
            or not os.path.ismount(boot_dir)
            or not os.path.isdir("/boot/grub")
            or not os.path.isfile("/usr/share/finn/version")
            or not os.path.isdir("/etc/grub.d")):
        return False
    if hasattr(os, "geteuid") and os.geteuid() != 0:
        return False
    mkconfig = shutil.which(grub_mkconfig_bin) or (
        grub_mkconfig_bin if os.path.isabs(grub_mkconfig_bin) and os.path.isfile(grub_mkconfig_bin) else None
    )
    if not mkconfig:
        return False

    try:
        _write("/usr/share/finn/ota/grub-ab.cfg", MENU_CFG, 0o644)
        _write("/etc/grub.d/09_finnos_ab", _DROP_IN, 0o755)

        # 10_linux would add a second "FinnOS Linux" entry rooted at the
        # install slot's fixed UUID, which boots A no matter what the slots
        # say. The menu above is the only FinnOS entry on an A/B machine.
        ten_linux = "/etc/grub.d/10_linux"
        if os.path.isfile(ten_linux):
            mode = os.stat(ten_linux).st_mode
            if mode & stat.S_IXUSR:
                os.chmod(ten_linux, mode & ~0o111)

        return _regenerate(mkconfig, Path(boot_dir) / "grub")
    except OSError:
        return False


def boot_files_dir(boot_dir: str, slot: str) -> str:
    return os.path.join(boot_dir, "finnos", slot)


def seed_slot_boot_files(boot_dir: str, slot: str, source_slot: Optional[str]) -> bool:
    """Copy vmlinuz/initramfs.img for `slot` from a real kernel on the ESP.

    Prefers the running slot's own directory; falls back to the ESP root,
    which is where an installer that predates /finnos/<slot>/ put them.
    """
    target = boot_files_dir(boot_dir, slot)
    candidates = []
    if source_slot in ("a", "b"):
        candidates.append(boot_files_dir(boot_dir, source_slot))
    candidates.append(boot_dir)
    for src_dir in candidates:
        have = [
            n
            for n in ("vmlinuz", "initramfs.img")
            if os.path.isfile(os.path.join(src_dir, n)) and os.path.getsize(os.path.join(src_dir, n))
        ]
        if len(have) != 2:
            continue
        if os.path.realpath(src_dir) == os.path.realpath(target):
            return True
        os.makedirs(target, exist_ok=True)
        for name in have:
            shutil.copyfile(os.path.join(src_dir, name), os.path.join(target, name))
        return True
    return False
