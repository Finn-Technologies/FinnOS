"""Pluggable A/B slot and bootloader state backends for finn-update.

Supports:
  - FakeBootBackend: file-backed slots + bootloader simulator for host tests
  - SystemdBootBackend: systemd-boot BLS entries with +tries boot assessment
  - GrubBootBackend: GRUB2 grubenv boot-counting and automatic fallback
"""

from __future__ import annotations

import abc
import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
from collections.abc import Callable
from contextlib import suppress
from dataclasses import dataclass, field
from pathlib import Path
from typing import BinaryIO, Dict, Optional

from .bootmenu import boot_files_dir, install_menu, seed_slot_boot_files
from .config import DEFAULT_STATE_DIR
from .slot import check_layout, filesystem_id, prepare_slot, shared_data

DEFAULT_SLOT_A = "/dev/disk/by-partlabel/FINNOS_A"
DEFAULT_SLOT_B = "/dev/disk/by-partlabel/FINNOS_B"
_BLS_TRIES_RE = re.compile(r"^finnos-([ab])(?:\+(\d+)(?:-(\d+))?)?\.conf$")
_CMDLINE_SLOT_RE = re.compile(r"(?:^|\s)finn\.slot=([ab])(?:\s|$)")
_CMDLINE_PARTLABEL_RE = re.compile(r"(?:^|\s)root=PARTLABEL=FINNOS_([AB])(?:\s|$)")


class BackendError(Exception):
    """Bootloader or slot staging failure."""


@dataclass
class SlotStatus:
    backend: str
    layout: str  # "ab" or "single"
    active_slot: Optional[str]
    booted_slot: Optional[str]
    inactive_slot: Optional[str]
    pending_slot: Optional[str]
    tries_left: int | None
    slot_committed: bool
    slot_versions: Dict[str, Optional[str]] = field(default_factory=lambda: {"a": None, "b": None})
    slot_devices: Dict[str, Optional[str]] = field(default_factory=lambda: {"a": None, "b": None})
    notes: Optional[str] = None


def other_slot(slot: str) -> str:
    if slot == "a":
        return "b"
    if slot == "b":
        return "a"
    raise BackendError(f"invalid slot name: {slot!r}")


def validate_boot_tries(backend: str, tries: int) -> None:
    # The installed GRUB menu only knows the three explicit counter states.
    limit = 3 if backend == "grub" else 2**31 - 1
    if type(tries) is not int or not 1 <= tries <= limit:
        raise BackendError(f"{backend} requires a boot count between 1 and {limit}")


def update_target(status: SlotStatus, slot: str) -> str:
    if status.layout != "ab" or not status.booted_slot:
        raise BackendError("cannot stage A/B image on single-slot installation")
    if status.pending_slot or not status.slot_committed or status.booted_slot != status.active_slot:
        raise BackendError("finish or roll back the pending update before starting another")
    if slot != other_slot(status.booted_slot):
        raise BackendError(f"refusing to overwrite booted slot {status.booted_slot!r}")
    source = status.slot_devices.get(status.booted_slot)
    target = status.slot_devices.get(slot)
    if not source or not target:
        raise BackendError("both slot devices must be present")
    try:
        a, b = os.stat(source), os.stat(target)
    except OSError as exc:
        raise BackendError(f"cannot inspect the update slots: {exc}") from exc
    if os.path.samestat(a, b) or (
        stat.S_ISBLK(a.st_mode) and stat.S_ISBLK(b.st_mode) and a.st_rdev == b.st_rdev
    ):
        raise BackendError("both slots refer to the same device")
    return target


def read_booted_slot_from_cmdline(cmdline_path: str = "/proc/cmdline") -> Optional[str]:
    try:
        with open(cmdline_path, "r", encoding="utf-8") as f:
            text = f.read().strip()
    except OSError:
        return None
    m = _CMDLINE_SLOT_RE.search(text)
    if m:
        return m.group(1)
    m = _CMDLINE_PARTLABEL_RE.search(text)
    if m:
        return m.group(1).lower()
    return None


def _read_version_file(version_path: str) -> Optional[str]:
    try:
        with open(version_path, "r", encoding="utf-8") as f:
            val = f.read().strip()
        return val or None
    except OSError:
        return None


def _loader_value(name: str) -> str:
    # The ESP is private to root. These read-only firmware records also
    # describe the boot in a signed-in Settings session.
    var = Path("/sys/firmware/efi/efivars") / f"{name}-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
    try:
        return var.read_bytes()[4:].decode("utf-16-le").rstrip("\0")
    except (OSError, UnicodeError):
        return ""


def _boot_id() -> str:
    try:
        return Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    except OSError:
        return ""


def _check_slot_filesystem(path: str, operation: str, *, readonly: bool = False) -> None:
    if operation == "e2fsck":
        flags = ["-fn" if readonly else "-fp"]
        # A corrected filesystem (status 1) is usable without a reboot.
        allowed = (0,) if readonly else (0, 1)
    elif operation == "resize2fs":
        flags = []
        allowed = (0,)
    else:
        raise ValueError(f"unknown filesystem operation: {operation}")
    proc = subprocess.run(
        [operation, *flags, path], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, text=True, errors="replace", check=False,
    )
    if proc.returncode not in allowed:
        detail = proc.stdout.strip()[-500:]
        raise BackendError(f"{operation} failed on {path} (status {proc.returncode}): {detail}")


def _copy_image(image: str, dst: BinaryIO, size: int) -> None:
    with open(image, "rb") as src:
        if os.fstat(src.fileno()).st_size != size:
            raise BackendError("staged image size changed before the write")
        remaining = size
        while remaining:
            chunk = src.read(min(1024 * 1024, remaining))
            if not chunk or dst.write(chunk) != len(chunk):
                raise BackendError("incomplete slot write")
            remaining -= len(chunk)
        if src.read(1):
            raise BackendError("staged image grew during the write")
    dst.flush()
    os.fsync(dst.fileno())


def _write_block_image(
    target: str, device_id: int, image: str, size: int, before_write: Callable[[], None] | None = None,
) -> None:
    if os.stat("/").st_dev == device_id:
        raise BackendError(f"refusing to overwrite the running root on {target}")
    for tool in ("e2fsck", "resize2fs"):
        if not shutil.which(tool):
            raise BackendError(f"{tool} is required to install an ext4 slot")

    # On Linux, O_EXCL on a block device also rejects an active filesystem
    # or another kernel holder. Keep the claim until the last write is durable.
    fd = os.open(target, os.O_RDWR | os.O_EXCL | os.O_NOFOLLOW)
    with os.fdopen(fd, "r+b") as dst:
        info = os.fstat(dst.fileno())
        if not stat.S_ISBLK(info.st_mode) or info.st_rdev != device_id:
            raise BackendError(f"the slot device changed before opening {target}")
        capacity = dst.seek(0, os.SEEK_END)
        if size > capacity:
            raise BackendError(f"image requires {size} bytes but {target} holds only {capacity}")
        _check_slot_filesystem(image, "e2fsck", readonly=True)
        dst.seek(0)
        if before_write:
            before_write()
        _copy_image(image, dst, size)

    for tool in ("e2fsck", "resize2fs"):
        if os.stat(target).st_rdev != device_id:
            raise BackendError(f"the slot device changed after writing {target}")
        _check_slot_filesystem(target, tool)


def _write_slot_image(
    target_dev: str, image_path: str, before_write: Callable[[], None] | None = None,
) -> None:
    """Require an existing slot and a complete, nonempty source image."""
    try:
        target = os.path.realpath(target_dev)
        image = os.path.abspath(image_path)
        dest, source = os.stat(target), os.stat(image)
        if not stat.S_ISREG(source.st_mode) or not source.st_size:
            raise BackendError(f"invalid or empty staged image: {image}")
        if os.path.samestat(dest, source):
            raise BackendError("the image and target slot must be different files")
        if stat.S_ISBLK(dest.st_mode):
            _write_block_image(target, dest.st_rdev, image, source.st_size, before_write)
            return
        if not stat.S_ISREG(dest.st_mode):
            raise BackendError(f"expected a block device or slot file: {target}")

        # A file-backed slot can be replaced atomically. Preserve the configured
        # symlink and do not leave a partial image after an interrupted copy.
        fd, tmp = tempfile.mkstemp(prefix=".slot-", dir=os.path.dirname(target))
        try:
            with os.fdopen(fd, "wb") as dst:
                _copy_image(image, dst, source.st_size)
            if before_write:
                before_write()
            os.replace(tmp, target)
        finally:
            with suppress(FileNotFoundError):
                os.unlink(tmp)
    except OSError as exc:
        raise BackendError(f"cannot stage {image_path} on {target_dev}: {exc}") from exc


def _stage_system(
    status: SlotStatus, slot: str, image: str, version: str, boot_dir: str,
    before_write: Callable[[], None] | None = None,
) -> bool:
    target = os.path.realpath(update_target(status, slot))
    source = os.path.realpath(status.slot_devices[status.booted_slot])
    boot = Path(boot_dir).resolve()
    # File-backed tests and disposable loop devices use private boot trees.
    # Every installed partition must match the running disk before the write.
    simulation = boot != Path("/boot") and all(
        os.path.isfile(path) or re.fullmatch(r"/dev/loop[0-9]+", path) for path in (source, target)
    )
    try:
        if not simulation:
            check_layout(source, target, slot, boot)
            _require_boot_files(boot_dir, status.booted_slot)
            target_uuid = filesystem_id(Path(target), allow_blank=True)
            if target_uuid == filesystem_id(Path(source)):
                raise ValueError("duplicate slot filesystem IDs")
        _write_slot_image(target, image, before_write)
        if not simulation:
            prepare_slot(source, target, slot, version, boot, target_uuid)
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        raise BackendError(f"cannot prepare slot {slot}: {exc}") from exc
    return not simulation


def _require_boot_files(boot_dir: str, slot: str) -> None:
    for name in ("vmlinuz", "initramfs.img"):
        path = Path(boot_files_dir(boot_dir, slot)) / name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise BackendError(f"slot {slot} has a missing or empty boot file: {path}")


def _replace_text(path: Path, text: str, *, public: bool = False) -> None:
    path.parent.mkdir(exist_ok=True, parents=True)
    if path.is_symlink():
        raise BackendError(f"unexpected link at {path.name}")
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", encoding="utf-8", delete=False) as out:
        try:
            out.write(text)
            if public:
                os.fchmod(out.fileno(), 0o644)
            out.flush()
            os.fsync(out.fileno())
            os.replace(out.name, path)
        finally:
            Path(out.name).unlink(missing_ok=True)


class BootBackend(abc.ABC):
    name: str = "base"

    @abc.abstractmethod
    def get_status(self) -> SlotStatus:
        """Return current slot and boot-assessment state."""

    @abc.abstractmethod
    def get_slot_device(self, slot: str) -> Optional[str]:
        """Return path to the block device or file backing `slot` ('a' or 'b')."""

    @abc.abstractmethod
    def stage_image(self, slot: str, image_path: str, version: str) -> None:
        """Write a verified slot image to the inactive `slot`."""

    @abc.abstractmethod
    def mark_bootable_once(self, slot: str, tries: int = 3, version: Optional[str] = None) -> None:
        """Arm `slot` for trial boot with `tries` attempts."""

    @abc.abstractmethod
    def commit_booted_slot(self) -> str:
        """Commit the currently booted slot as known-good active slot."""

    @abc.abstractmethod
    def rollback(self, reason: str = "") -> str:
        """Revert boot selection to the previous known-good slot."""


class FakeBootBackend(BootBackend):
    """File-backed A/B slot backend and bootloader simulator for host testing."""

    name = "fake"

    def __init__(self, state_dir: str, initial_version: str = "0.2.0") -> None:
        self.state_dir = os.path.abspath(state_dir)
        self.slots_dir = os.path.join(self.state_dir, "slots")
        self.state_file = os.path.join(self.state_dir, "fake_backend.json")
        self.initial_version = initial_version
        self._ensure_initialized()

    def _ensure_initialized(self) -> None:
        os.makedirs(self.slots_dir, exist_ok=True)
        for s in ("a", "b"):
            p = self.get_slot_device(s)
            if p and not os.path.exists(p):
                with open(p, "wb") as f:
                    f.write(b"")
        if not os.path.exists(self.state_file):
            state = {
                "active_slot": "a",
                "booted_slot": "a",
                "pending_slot": None,
                "tries_left": 0,
                "committed": True,
                "slot_versions": {"a": self.initial_version, "b": None},
                "staged_versions": {"a": None, "b": None},
                "boot_history": [],
            }
            self._save_state(state)

    def _load_state(self) -> dict:
        with open(self.state_file, "r", encoding="utf-8") as f:
            return json.load(f)

    def _save_state(self, state: dict) -> None:
        tmp = self.state_file + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(state, f, indent=2, sort_keys=True)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, self.state_file)

    def get_slot_device(self, slot: str) -> str:
        if slot not in ("a", "b"):
            raise BackendError(f"invalid slot: {slot!r}")
        return os.path.join(self.slots_dir, f"{slot}.img")

    def get_status(self) -> SlotStatus:
        st = self._load_state()
        booted = st["booted_slot"]
        return SlotStatus(
            backend=self.name,
            layout="ab",
            active_slot=st["active_slot"],
            booted_slot=booted,
            inactive_slot=other_slot(booted),
            pending_slot=st["pending_slot"],
            tries_left=int(st["tries_left"]),
            slot_committed=bool(st["committed"]),
            slot_versions=dict(st["slot_versions"]),
            slot_devices={"a": self.get_slot_device("a"), "b": self.get_slot_device("b")},
        )

    def stage_image(self, slot: str, image_path: str, version: str) -> None:
        target = update_target(self.get_status(), slot)
        st = self._load_state()
        _write_slot_image(target, image_path)
        st.setdefault("staged_versions", {"a": None, "b": None})[slot] = version
        self._save_state(st)

    def mark_bootable_once(self, slot: str, tries: int = 3, version: Optional[str] = None) -> None:
        if slot not in ("a", "b"):
            raise BackendError(f"invalid slot: {slot!r}")
        validate_boot_tries(self.name, tries)
        st = self._load_state()
        if slot == st["booted_slot"]:
            raise BackendError(f"slot {slot!r} is already booted")
        st["pending_slot"] = slot
        st["tries_left"] = int(tries)
        st["committed"] = False
        if version is not None:
            st.setdefault("staged_versions", {"a": None, "b": None})[slot] = version
        self._save_state(st)

    def simulate_boot(self) -> str:
        """Simulate firmware/bootloader power-on boot counting and rollback."""
        st = self._load_state()
        pending = st.get("pending_slot")
        tries = int(st.get("tries_left", 0))
        if pending in ("a", "b"):
            if tries > 0:
                st["tries_left"] = tries - 1
                st["booted_slot"] = pending
                st["committed"] = False
                st["boot_history"].append(
                    {"action": "trial_boot", "slot": pending, "tries_remaining": st["tries_left"]}
                )
            else:
                # Boot tries exhausted without health commit -> automatic rollback!
                prev = st["active_slot"]
                st["pending_slot"] = None
                st["tries_left"] = 0
                st["booted_slot"] = prev
                st["committed"] = True
                st["boot_history"].append(
                    {"action": "auto_rollback", "failed_slot": pending, "restored_slot": prev}
                )
        else:
            st["booted_slot"] = st["active_slot"]
            st["committed"] = True
            st["boot_history"].append({"action": "normal_boot", "slot": st["active_slot"]})

        self._save_state(st)
        return st["booted_slot"]

    def commit_booted_slot(self) -> str:
        st = self._load_state()
        booted = st["booted_slot"]
        st["active_slot"] = booted
        staged = st.get("staged_versions", {}).get(booted)
        if staged:
            st["slot_versions"][booted] = staged
            st["staged_versions"][booted] = None
        st["pending_slot"] = None
        st["tries_left"] = 0
        st["committed"] = True
        self._save_state(st)
        return booted

    def rollback(self, reason: str = "") -> str:
        st = self._load_state()
        pending = st.get("pending_slot")
        if pending:
            target = st["active_slot"]
            st["pending_slot"] = None
            st["tries_left"] = 0
            st["committed"] = st["booted_slot"] == target
            st["boot_history"].append(
                {"action": "manual_rollback", "from": pending, "to": target, "reason": reason}
            )
            self._save_state(st)
            return target

        prev = other_slot(st["active_slot"])
        if not st["slot_versions"].get(prev):
            raise BackendError(f"cannot rollback: alternate slot {prev!r} has no recorded version")
        st["active_slot"] = prev
        st["pending_slot"] = None
        st["tries_left"] = 0
        st["boot_history"].append(
            {"action": "manual_rollback", "from": st["booted_slot"], "to": prev, "reason": reason}
        )
        self._save_state(st)
        return prev


class SystemdBootBackend(BootBackend):
    """systemd-boot BLS Automatic Boot Assessment (+tries) backend."""

    name = "systemd-boot"

    def __init__(
        self,
        boot_dir: str = "/boot",
        cmdline_path: str = "/proc/cmdline",
        version_path: str = "/usr/share/finn/version",
        slot_a: str = DEFAULT_SLOT_A,
        slot_b: str = DEFAULT_SLOT_B,
        bootctl_bin: str = "bootctl",
        state_dir: str = DEFAULT_STATE_DIR,
    ) -> None:
        self.boot_dir = boot_dir
        self.entries_dir = os.path.join(boot_dir, "loader", "entries")
        self.cmdline_path = cmdline_path
        self.version_path = version_path
        self.slot_devices_cfg = {"a": slot_a, "b": slot_b}
        self.bootctl_bin = bootctl_bin
        self.state_dir = state_dir

    def _has_ab_layout(self) -> bool:
        return os.path.exists(self.slot_devices_cfg["a"]) and os.path.exists(
            self.slot_devices_cfg["b"]
        )

    def get_slot_device(self, slot: str) -> Optional[str]:
        if slot not in ("a", "b"):
            raise BackendError(f"invalid slot: {slot!r}")
        dev = self.slot_devices_cfg[slot]
        return dev if os.path.exists(dev) else None

    def _scan_entries(self) -> Dict[str, dict]:
        found: Dict[str, dict] = {}
        if not os.path.isdir(self.entries_dir):
            return found
        try:
            names = sorted(os.listdir(self.entries_dir))
        except PermissionError:
            return found
        for fname in names:
            m = _BLS_TRIES_RE.match(fname)
            if not m:
                continue
            slot = m.group(1)
            if slot in found:
                raise BackendError(f"multiple boot entries for slot {slot}")
            tries = int(m.group(2)) if m.group(2) is not None else None
            done = int(m.group(3)) if m.group(3) is not None else 0
            found[slot] = {
                "filename": fname,
                "path": os.path.join(self.entries_dir, fname),
                "tries": tries,
                "done": done,
            }
        return found

    def _metadata(self) -> Path:
        # The next boot has its own /var. Keep the version record visible
        # from either slot, while respecting private test state directories.
        if self.state_dir == DEFAULT_STATE_DIR and self.boot_dir == "/boot":
            data = shared_data()
            if data:
                return data / ".finn-slots.json"
        return Path(self.state_dir) / "slots_meta.json"

    def _load_meta(self) -> dict:
        for p in (self._metadata(), Path(self.state_dir) / "slots_meta.json"):
            if p.is_symlink():
                raise BackendError("unexpected link at slot metadata")
            try:
                meta = json.loads(p.read_text(encoding="utf-8"))
            except (FileNotFoundError, PermissionError):
                continue
            if (not isinstance(meta, dict) or meta.get("active_slot") not in (None, "a", "b")
                    or not all(isinstance(meta.get(key, {}), dict) for key in ("slot_versions", "staged_versions", "trial"))):
                raise BackendError("invalid slot metadata")
            return meta
        return {"slot_versions": {"a": None, "b": None}, "active_slot": None}

    def _save_meta(self, meta: dict) -> None:
        _replace_text(self._metadata(), json.dumps(meta, indent=2, sort_keys=True) + "\n", public=True)

    @staticmethod
    def _read_trial(meta: dict, booted: str) -> tuple[str | None, int | None]:
        trial = meta.get("trial", {})
        target = trial.get("slot")
        if target not in ("a", "b"):
            return None, 0
        if booted != target:
            # An exhausted trial leaves metadata behind on the next boot
            # of the confirmed slot. Only the original boot is pre-restart.
            if trial.get("boot_id") and trial["boot_id"] == _boot_id():
                return target, trial.get("tries")
            return None, 0
        for name in ("LoaderBootCountPath", "LoaderEntrySelected"):
            entry = _loader_value(name).replace("\\", "/").rsplit("/", 1)[-1]
            match = _BLS_TRIES_RE.fullmatch(entry)
            if match and match[1] == booted and match[2] is not None:
                return target, int(match[2])
        return target, None

    def get_status(self) -> SlotStatus:
        ab = self._has_ab_layout()
        booted = read_booted_slot_from_cmdline(self.cmdline_path)
        entries = self._scan_entries()
        meta = self._load_meta()
        versions = dict(meta.get("slot_versions", {"a": None, "b": None}))

        if not ab:
            cur_ver = _read_version_file(self.version_path)
            return SlotStatus(
                backend=self.name,
                layout="single",
                active_slot=None,
                booted_slot=None,
                inactive_slot=None,
                pending_slot=None,
                tries_left=0,
                slot_committed=True,
                slot_versions={"a": cur_ver, "b": None},
                slot_devices={"a": None, "b": None},
                notes="Single-partition install detected; A/B slots FINNOS_A/FINNOS_B are not present.",
            )

        if booted is None:
            booted = meta.get("active_slot") or "a"
        if booted and not versions.get(booted):
            versions[booted] = _read_version_file(self.version_path)

        pending_slot = None
        tries_left = 0
        for s, info in entries.items():
            # The final attempt runs with +0 on disk. It is still eligible
            # for confirmation until the loader returns to the stable slot.
            if info["tries"] is not None and (info["tries"] > 0 or s == booted):
                pending_slot = s
                tries_left = info["tries"]
        if not entries:
            pending_slot, tries_left = self._read_trial(meta, booted)
        if pending_slot and pending_slot != booted:
            versions[pending_slot] = meta.get("staged_versions", {}).get(pending_slot)

        active = meta.get("active_slot")
        if active is None:
            for s, info in entries.items():
                if info["tries"] is None:
                    active = s
                    break
        if active is None:
            active = booted

        committed = pending_slot != booted and (
            booted not in entries or entries[booted]["tries"] is None
        )
        notes = None
        # A previous client could create a counted entry without its kernel.
        # A desktop reader may see only the public trial record, not the ESP.
        if pending_slot and pending_slot in entries:
            try:
                _require_boot_files(self.boot_dir, pending_slot)
            except BackendError as error:
                notes = str(error)

        return SlotStatus(
            backend=self.name,
            layout="ab",
            active_slot=active,
            booted_slot=booted,
            inactive_slot=other_slot(booted),
            pending_slot=pending_slot,
            tries_left=tries_left,
            slot_committed=committed,
            notes=notes,
            slot_versions=versions,
            slot_devices={
                "a": self.get_slot_device("a"),
                "b": self.get_slot_device("b"),
            },
        )

    def _confirmed_entry(self, entries: dict, slot: str) -> dict:
        entry = entries.get(slot)
        if not entry or entry["tries"] is not None:
            raise BackendError("no confirmed boot entry for rollback")
        path = Path(entry["path"])
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise BackendError(f"invalid boot entry for rollback: {path}")
        _require_boot_files(self.boot_dir, slot)
        return entry

    def stage_image(self, slot: str, image_path: str, version: str) -> None:
        st = self.get_status()

        def retire_entry() -> None:
            # A previous installation in this slot ceases to be a safe
            # rollback destination as soon as its first block is replaced.
            entries = self._scan_entries()
            self._confirmed_entry(entries, st.booted_slot)
            entry = entries.get(slot)
            if entry:
                Path(entry["path"]).unlink()

        prepared = _stage_system(st, slot, image_path, version, self.boot_dir, retire_entry)
        if not prepared and not seed_slot_boot_files(self.boot_dir, slot, st.booted_slot):
            raise BackendError(
                f"cannot stage slot {slot}: no complete vmlinuz/initramfs.img pair "
                f"on the running slot or at {self.boot_dir}"
            )
        meta = self._load_meta()
        meta["active_slot"] = st.active_slot
        meta.pop("trial", None)
        meta["slot_versions"] = st.slot_versions.copy()
        meta["slot_versions"][slot] = None
        meta.setdefault("staged_versions", {})[slot] = version
        self._save_meta(meta)

    @staticmethod
    def _is_finn_boot() -> bool:
        return _loader_value("LoaderInfo").startswith("finn-boot ")

    def _run_bootctl(self, *args: str) -> None:
        if not (shutil.which(self.bootctl_bin) or (os.path.isabs(self.bootctl_bin) and os.path.isfile(self.bootctl_bin))):
            raise BackendError(f"{self.bootctl_bin} not found")
        proc = subprocess.run(
            [self.bootctl_bin, f"--esp-path={self.boot_dir}", *args],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            raise BackendError(
                f"bootctl {' '.join(args)} failed: {proc.stderr.strip() or proc.stdout.strip()}"
            )

    _TRIAL_MASK = "systemd.mask=systemd-bless-boot.service"

    def _entry(self, slot: str, running: dict | None, *, trial: bool) -> str:
        options = "quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles"
        if running:
            for line in Path(running["path"]).read_text().splitlines():
                parts = line.split(None, 1)
                if len(parts) == 2 and parts[0] == "options":
                    options = parts[1]
                    break
        # Keep the installed console, storage and graphics options. A trial
        # must wait for FinnOS health checks, even at an unattended greeter.
        args = [token for token in options.split() if token not in ("ro", "rw", self._TRIAL_MASK)
                and not token.startswith(("root=", "finn.slot=", "initrd="))]
        prefix = [f"root=PARTLABEL=FINNOS_{slot.upper()}", "rw", f"finn.slot={slot}"]
        if trial:
            args.append(self._TRIAL_MASK)
        key = "sort-key finnos-0\n" if trial else ""
        return (
            f"title FinnOS ({slot.upper()})\n{key}"
            f"linux /finnos/{slot}/vmlinuz\n"
            f"initrd /finnos/{slot}/initramfs.img\n"
            f"options {' '.join(prefix + args)}\n"
        )

    def _loader_default(self, pattern: str) -> None:
        path = Path(self.boot_dir) / "loader/loader.conf"
        previous = path.read_text().splitlines() if path.exists() else []
        lines = [line for line in previous if line.split()[:1] != ["default"]]
        _replace_text(path, "\n".join([f"default {pattern}", *lines]) + "\n")

    def mark_bootable_once(self, slot: str, tries: int = 3, version: Optional[str] = None) -> None:
        st = self.get_status()
        if st.layout != "ab":
            raise BackendError("cannot arm A/B boot on single-slot installation")
        if (st.pending_slot or st.active_slot != st.booted_slot or not st.slot_committed
                or slot != other_slot(st.booted_slot)):
            raise BackendError(f"invalid target slot for trial boot: {slot!r}")
        validate_boot_tries(self.name, tries)
        _require_boot_files(self.boot_dir, slot)
        entries = self._scan_entries()
        target = Path(self.entries_dir) / f"finnos-{slot}+{tries}.conf"
        contents = self._entry(slot, self._confirmed_entry(entries, st.booted_slot), trial=True)
        loader = Path(self.boot_dir) / "loader/loader.conf"
        previous = loader.read_text() if loader.exists() else None
        finn_boot = self._is_finn_boot()
        meta = self._load_meta()
        if version:
            meta.setdefault("staged_versions", {})[slot] = version
        if slot in entries:
            Path(entries[slot]["path"]).unlink()
        _replace_text(target, contents)
        try:
            # An exact systemd-boot default overrides even +0. Let its sorted
            # list choose between the two slots, skipping exhausted entries.
            # Finn's picker checks counters when matching a stable slot ID.
            stable = f"finnos-{slot}.conf"
            self._loader_default(f"finnos-{st.booted_slot}.conf" if finn_boot else "finnos-?.conf")
            self._run_bootctl("set-default", stable if finn_boot else "")
            self._run_bootctl("set-oneshot", target.name if finn_boot else stable)
            meta["trial"] = {"slot": slot, "tries": tries, "boot_id": _boot_id()}
            self._save_meta(meta)
        except (BackendError, OSError):
            target.unlink(missing_ok=True)
            if previous is None:
                loader.unlink(missing_ok=True)
            else:
                _replace_text(loader, previous)
            raise

    def commit_booted_slot(self) -> str:
        st = self.get_status()
        if st.layout != "ab" or not st.booted_slot:
            raise BackendError("cannot commit slot on non-A/B layout")
        slot = st.booted_slot
        entry = self._scan_entries().get(slot)
        if not entry or st.pending_slot not in (None, slot):
            raise BackendError("boot the trial slot before committing it")
        _require_boot_files(self.boot_dir, slot)
        name = f"finnos-{slot}.conf"
        path = Path(entry["path"])
        confirmed = path.with_name(name)
        self._run_bootctl("set-oneshot", "")
        if path != confirmed:
            _replace_text(confirmed, self._entry(slot, entry, trial=False))
        try:
            self._run_bootctl("set-default", name)
        except BackendError:
            if path != confirmed:
                confirmed.unlink(missing_ok=True)
            raise
        if path != confirmed:
            path.unlink()
        self._loader_default(name)
        meta = self._load_meta()
        meta["active_slot"] = slot
        meta.pop("trial", None)
        staged = meta.get("staged_versions", {}).pop(slot, None)
        meta.setdefault("slot_versions", {})[slot] = staged or _read_version_file(self.version_path)
        self._save_meta(meta)
        return slot

    def rollback(self, reason: str = "") -> str:
        st = self.get_status()
        if st.layout != "ab" or not st.booted_slot:
            raise BackendError("cannot rollback on single-slot layout")
        entries = self._scan_entries()
        target = st.active_slot if st.pending_slot else other_slot(st.booted_slot)
        self._confirmed_entry(entries, target)
        name = f"finnos-{target}.conf"
        self._run_bootctl("set-oneshot", "")
        self._run_bootctl("set-default", name)
        self._loader_default(name)
        meta = self._load_meta()
        if st.pending_slot:
            Path(entries[st.pending_slot]["path"]).unlink()
            meta.get("staged_versions", {}).pop(st.pending_slot, None)
        meta["active_slot"] = target
        meta.pop("trial", None)
        self._save_meta(meta)
        return target


class GrubBootBackend(BootBackend):
    """GRUB2 grubenv-backed A/B slot backend."""

    name = "grub"
    _PUBLIC_KEYS = frozenset({
        "finn_active_slot", "finn_pending_slot", "finn_tries_left",
        "finn_version_a", "finn_version_b", "finn_staged_version_a", "finn_staged_version_b",
    })

    def __init__(
        self,
        boot_dir: str = "/boot",
        cmdline_path: str = "/proc/cmdline",
        version_path: str = "/usr/share/finn/version",
        slot_a: str = DEFAULT_SLOT_A,
        slot_b: str = DEFAULT_SLOT_B,
        grub_editenv_bin: str = "grub-editenv",
    ) -> None:
        self.boot_dir = boot_dir
        self.grubenv_path = os.path.join(boot_dir, "grub", "grubenv")
        self.cmdline_path = cmdline_path
        self.version_path = version_path
        self.slot_devices_cfg = {"a": slot_a, "b": slot_b}
        self.grub_editenv_bin = grub_editenv_bin

    def _has_ab_layout(self) -> bool:
        return os.path.exists(self.slot_devices_cfg["a"]) and os.path.exists(
            self.slot_devices_cfg["b"]
        )

    def get_slot_device(self, slot: str) -> Optional[str]:
        if slot not in ("a", "b"):
            raise BackendError(f"invalid slot: {slot!r}")
        dev = self.slot_devices_cfg[slot]
        return dev if os.path.exists(dev) else None

    def _read_grubenv(self) -> Dict[str, str]:
        env: Dict[str, str] = {}
        try:
            contents = Path(self.grubenv_path).read_text(encoding="utf-8", errors="replace")
        except FileNotFoundError:
            return env
        for line in contents.splitlines():
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            env[k] = v
        return env

    def _public_record(self) -> Path | None:
        data = shared_data() if os.path.normpath(self.boot_dir) == "/boot" else None
        return data / ".finn-grub.json" if data else None

    def _status_environment(self, booted: str | None) -> dict[str, str]:
        try:
            return self._read_grubenv()
        except PermissionError:
            if os.geteuid() == 0:
                raise
        # A desktop user cannot read a private ESP. Only an explicit update
        # action publishes these fields. A boot can consume tries afterwards.
        path = self._public_record()
        env = {}
        if path and not path.is_symlink():
            with suppress(OSError, ValueError):
                record = json.loads(path.read_text())
                if isinstance(record, dict):
                    env = {k: v for k, v in record.items() if k in self._PUBLIC_KEYS and isinstance(v, str)}
                    if record.get("boot_id") and record["boot_id"] == _boot_id():
                        return env
        if booted:
            with suppress(OSError):
                cmdline = Path(self.cmdline_path).read_text()
                counter = re.search(r"(?:^|\s)finn\.tries_left=([0-2])(?:\s|$)", cmdline)
                if counter:
                    env.update(finn_active_slot=other_slot(booted), finn_pending_slot=booted,
                               finn_tries_left=counter[1])
                    return env
        if env.get("finn_pending_slot") == booted and booted:
            env.pop("finn_tries_left", None)
        else:
            env.pop("finn_pending_slot", None)
        return env

    def _write_grubenv_vars(self, updates: dict[str, str]) -> None:
        if any(any(c in value for c in "\r\n\0") for value in updates.values()):
            raise BackendError("invalid GRUB environment value")
        self._store_grubenv(updates)
        record = self._public_record()
        if record:
            # A cache failure must never undo or misreport a completed change
            # to the actual boot selection. Only grubenv governs root actions.
            with suppress(OSError, BackendError):
                env = {k: v for k, v in self._read_grubenv().items() if k in self._PUBLIC_KEYS}
                _replace_text(record, json.dumps(dict(env, boot_id=_boot_id())) + "\n", public=True)

    def _store_grubenv(self, updates: dict[str, str]) -> None:
        if shutil.which(self.grub_editenv_bin) or (os.path.isabs(self.grub_editenv_bin) and os.path.isfile(self.grub_editenv_bin)):
            args = [self.grub_editenv_bin, self.grubenv_path, "set"]
            args.extend(f"{k}={v}" for k, v in updates.items())
            proc = subprocess.run(args, capture_output=True, text=True, check=False)
            if proc.returncode != 0:
                raise BackendError(
                    f"grub-editenv failed: {proc.stderr.strip() or proc.stdout.strip()}"
                )
            return

        # Spec-compliant 1024-byte GRUB environment block writer when grub-editenv is absent
        env = self._read_grubenv()
        env.update(updates)
        header = "# GRUB Environment Block\n"
        body = "".join(f"{k}={v}\n" for k, v in sorted(env.items()))
        raw = (header + body).encode("utf-8")
        if len(raw) > 1024:
            raise BackendError("grubenv block exceeds 1024 bytes")
        padded = raw + b"#" * (1024 - len(raw))
        _replace_text(Path(self.grubenv_path), padded.decode("utf-8"))

    def get_status(self) -> SlotStatus:
        ab = self._has_ab_layout()
        booted = read_booted_slot_from_cmdline(self.cmdline_path)
        if not ab:
            cur_ver = _read_version_file(self.version_path)
            return SlotStatus(
                backend=self.name,
                layout="single",
                active_slot=None,
                booted_slot=None,
                inactive_slot=None,
                pending_slot=None,
                tries_left=0,
                slot_committed=True,
                slot_versions={"a": cur_ver, "b": None},
                slot_devices={"a": None, "b": None},
                notes="Single-partition install detected; A/B slots FINNOS_A/FINNOS_B are not present.",
            )

        env = self._status_environment(booted)
        active = env.get("finn_active_slot") or booted or "a"
        booted = booted or active
        pending = env.get("finn_pending_slot") or None
        if active not in ("a", "b") or pending not in (None, other_slot(active)):
            raise BackendError("invalid GRUB slot selection")
        tries_raw = env.get("finn_tries_left") if pending else "0"
        if tries_raw not in (None, "0", "1", "2", "3"):
            raise BackendError("invalid GRUB boot count")
        tries = int(tries_raw) if tries_raw is not None else None

        versions = {slot: env.get(f"finn_version_{slot}") or None for slot in ("a", "b")}
        if pending:
            versions[pending] = env.get(f"finn_staged_version_{pending}") or None
        versions[booted] = _read_version_file(self.version_path) or versions[booted]

        committed = pending != booted
        return SlotStatus(
            backend=self.name,
            layout="ab",
            active_slot=active,
            booted_slot=booted,
            inactive_slot=other_slot(booted),
            pending_slot=pending,
            tries_left=tries,
            slot_committed=committed,
            slot_versions=versions,
            slot_devices={
                "a": self.get_slot_device("a"),
                "b": self.get_slot_device("b"),
            },
        )

    def stage_image(self, slot: str, image_path: str, version: str) -> None:
        st = self.get_status()

        def retire_version() -> None:
            # A partially replaced slot can no longer be used for rollback.
            self._write_grubenv_vars({
                f"finn_version_{st.booted_slot}": st.slot_versions[st.booted_slot] or "",
                f"finn_version_{slot}": "",
                f"finn_staged_version_{slot}": "",
            })

        if not _stage_system(st, slot, image_path, version, self.boot_dir, retire_version):
            self._stage_slot_boot_files(slot)
        self._write_grubenv_vars({f"finn_staged_version_{slot}": version})

    def _stage_slot_boot_files(self, slot: str) -> None:
        """Put the kernel and initramfs where the slot menu entry reads them.

        A slot is a root filesystem, so its kernel and initramfs live on the
        ESP under /finnos/<slot>/. An update has to leave the slot it armed
        with a real kernel, and leave the slot it did not touch bootable, or
        the entry that is shown panics. Seed both from the running slot.
        """
        source = self._booted_or_active()
        for s in ("a", "b"):
            seeded = seed_slot_boot_files(self.boot_dir, s, source)
            if s == slot and not seeded:
                raise BackendError(
                    f"no kernel to seed slot {s!r} with: {self.boot_dir}/finnos/{source} "
                    f"and {self.boot_dir} hold no vmlinuz/initramfs.img"
                )

    def _booted_or_active(self) -> str:
        slot = read_booted_slot_from_cmdline(self.cmdline_path)
        if slot in ("a", "b"):
            return slot
        env = self._read_grubenv()
        active = env.get("finn_active_slot") or "a"
        return active if active in ("a", "b") else "a"

    def mark_bootable_once(self, slot: str, tries: int = 3, version: Optional[str] = None) -> None:
        st = self.get_status()
        if st.layout != "ab":
            raise BackendError("cannot arm A/B boot on single-slot installation")
        if st.pending_slot or st.active_slot != st.booted_slot or slot != other_slot(st.booted_slot):
            raise BackendError(f"invalid target slot for trial boot: {slot!r}")
        validate_boot_tries(self.name, tries)
        _require_boot_files(self.boot_dir, slot)
        _require_boot_files(self.boot_dir, st.booted_slot)
        updates = {
            "finn_active_slot": st.active_slot,
            "finn_pending_slot": slot,
            "finn_tries_left": str(tries),
            # The slot entries only exist while a trial boot is in flight.
            "finn_show_slots": "1",
        }
        with suppress(OSError):
            console = re.search(r"(?:^|\s)console=(ttyS0|ttyAMA0)(?:,|\s|$)", Path(self.cmdline_path).read_text())
            if console:
                updates["finn_serial"] = console[1]
        if version is not None:
            updates[f"finn_staged_version_{slot}"] = version
        # Publish the menu first. A failed refresh must leave the previous
        # system selected, even if the new root was already written.
        if os.path.normpath(self.boot_dir) == "/boot" and not install_menu(self.boot_dir):
            raise BackendError("cannot install the GRUB A/B menu")
        self._write_grubenv_vars(updates)

    def commit_booted_slot(self) -> str:
        st = self.get_status()
        if st.layout != "ab" or not st.booted_slot:
            raise BackendError("cannot commit slot on non-A/B layout")
        env = self._read_grubenv()
        booted = st.booted_slot
        if (st.pending_slot or st.active_slot) != booted:
            raise BackendError("boot the selected trial slot before committing it")
        _require_boot_files(self.boot_dir, booted)
        updates = {
            "finn_active_slot": booted,
            "finn_pending_slot": "",
            "finn_tries_left": "0",
            "finn_show_slots": "0",
        }
        staged_ver = env.get(f"finn_staged_version_{booted}") if st.pending_slot else None
        staged_ver = staged_ver or _read_version_file(self.version_path)
        if staged_ver:
            updates[f"finn_version_{booted}"] = staged_ver
            updates[f"finn_staged_version_{booted}"] = ""
        self._write_grubenv_vars(updates)
        return booted

    def rollback(self, reason: str = "") -> str:
        st = self.get_status()
        if st.layout != "ab":
            raise BackendError("cannot rollback on single-slot layout")
        if st.pending_slot:
            target = st.active_slot or other_slot(st.pending_slot)
        else:
            target = other_slot(st.booted_slot or st.active_slot or "a")
            if not st.slot_versions.get(target):
                raise BackendError(
                    f"cannot rollback: alternate slot {target!r} has no recorded version"
                )
        _require_boot_files(self.boot_dir, target)
        updates = {
            "finn_active_slot": target,
            "finn_pending_slot": "",
            "finn_tries_left": "0",
            "finn_show_slots": "0",
        }
        if st.pending_slot:
            updates[f"finn_staged_version_{st.pending_slot}"] = ""
        self._write_grubenv_vars(updates)
        return target


def select_backend(
    backend_name: str,
    state_dir: str,
    version_path: str = "/usr/share/finn/version",
    boot_dir: str = "/boot",
    slot_a: str = DEFAULT_SLOT_A,
    slot_b: str = DEFAULT_SLOT_B,
) -> BootBackend:
    if backend_name == "fake":
        cur_ver = _read_version_file(version_path) or "0.2.0"
        return FakeBootBackend(state_dir=state_dir, initial_version=cur_ver)
    if backend_name == "systemd-boot":
        return SystemdBootBackend(boot_dir=boot_dir, version_path=version_path, state_dir=state_dir,
                                  slot_a=slot_a, slot_b=slot_b)
    if backend_name == "grub":
        return GrubBootBackend(boot_dir=boot_dir, version_path=version_path, slot_a=slot_a, slot_b=slot_b)
    if backend_name == "auto":
        entries = Path(boot_dir) / "loader/entries"
        # GPT installs can carry both bootloaders. The BLS files sitting on
        # the same disk have no effect on a machine booted via the BIOS.
        if os.path.normpath(boot_dir) == "/boot":
            uefi = _loader_value("LoaderInfo").startswith(("finn-boot ", "systemd-boot ")) or (
                os.path.isdir("/sys/firmware/efi/efivars") and entries.is_dir()
            )
        else:
            uefi = entries.is_dir() and any(entries.glob("finnos-*.conf"))
        if uefi:
            return SystemdBootBackend(boot_dir=boot_dir, version_path=version_path, state_dir=state_dir,
                                      slot_a=slot_a, slot_b=slot_b)
        return GrubBootBackend(boot_dir=boot_dir, version_path=version_path, slot_a=slot_a, slot_b=slot_b)
    raise BackendError(f"unknown backend: {backend_name!r}")
