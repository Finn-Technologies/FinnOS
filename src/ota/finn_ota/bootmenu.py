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

# load_env with no argument reads the environment block GRUB located when it
# loaded this menu, which is the grubenv next to it. Naming a path here is a
# trap: $root is "hd0" without parentheses, so ($root)/grub/grubenv expands
# to the literal string "(hd0)/grub/grubenv" only by luck of quoting, and a
# form that misses takes every slot variable with it -- the menu then boots
# slot A no matter what an update armed. save_env is given the same path
# shape GRUB uses, or omitted.
load_env

if [ -z "$finn_active_slot" ]; then
    set finn_active_slot="a"
fi

set finn_boot_slot="$finn_active_slot"

if [ -n "$finn_pending_slot" ]; then
    if [ "$finn_tries_left" = "3" ]; then
        set finn_tries_left="2"
        set finn_boot_slot="$finn_pending_slot"
        save_env finn_tries_left
    elif [ "$finn_tries_left" = "2" ]; then
        set finn_tries_left="1"
        set finn_boot_slot="$finn_pending_slot"
        save_env finn_tries_left
    elif [ "$finn_tries_left" = "1" ]; then
        set finn_tries_left="0"
        set finn_boot_slot="$finn_pending_slot"
        save_env finn_tries_left
    else
        set finn_pending_slot=""
        set finn_tries_left="0"
        set finn_boot_slot="$finn_active_slot"
        save_env finn_pending_slot finn_tries_left
    fi
fi

# The daily entry. $root is the ESP; each slot's kernel and initramfs live
# beside this menu under /finnos/<slot>/, because a slot is a root
# filesystem and holds no kernel of its own.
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
    linux $finnos_kernel_dir/vmlinuz root=PARTLABEL=$finnos_root_slot rw finn.slot=$finnos_slot_letter quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3
    initrd $finnos_kernel_dir/initramfs.img
}

# There is deliberately no `set default=` here. The entry above is entry 0 and
# its root is derived from finn_boot_slot, which is already the trial slot
# while one is armed, so entry 0 boots the right slot in both cases. Pointing
# `default` at a per-slot --id looked equivalent and was not: a GRUB that
# ignores --id matching fell back to entry 0 (harmless), but the intent read
# as if the trial slot needed a different entry, and it does not.

# Per-slot entries: off unless Recovery Mode asked for them.
if [ "$finn_show_slots" = "1" ]; then
    menuentry "FinnOS (Slot A)" --id finnos-slot-a {
        search --no-floppy --label --set=root FINNOS_EFI
        linux /finnos/a/vmlinuz root=PARTLABEL=FINNOS_A rw finn.slot=a quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3
        initrd /finnos/a/initramfs.img
    }

    menuentry "FinnOS (Slot B)" --id finnos-slot-b {
        search --no-floppy --label --set=root FINNOS_EFI
        linux /finnos/b/vmlinuz root=PARTLABEL=FINNOS_B rw finn.slot=b quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3
        initrd /finnos/b/initramfs.img
    }
fi
"""

_DROP_IN = """\
#!/bin/sh
cat /usr/share/finn/ota/grub-ab.cfg
"""


def _write(path: str, text: str, mode: int) -> None:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)
    os.chmod(path, mode)


def install_menu(
    boot_dir: str = "/boot",
    grub_mkconfig_bin: str = "grub-mkconfig",
) -> bool:
    """Install this menu and regenerate grub.cfg on the ESP.

    Returns True when grub.cfg was regenerated, False when this machine is not
    one this can act on (no /etc/grub.d, no grub-mkconfig, not writable).
    Never raises: an update that has already verified and written a slot must
    not be reported as failed because the menu could not be refreshed, and a
    host that is not the installed machine (a test tree, a dev box) must not
    be modified.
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

        proc = subprocess.run(
            [mkconfig, "-o", os.path.join(boot_dir, "grub", "grub.cfg")],
            capture_output=True,
            text=True,
        )
        return proc.returncode == 0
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
