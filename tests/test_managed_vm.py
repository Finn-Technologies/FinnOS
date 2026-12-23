"""Opt-in ARM64 media check. All disk writes are confined to a fresh VM."""

import base64
import os
import platform
import re
import secrets
import select
import shutil
import subprocess
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch


class Console:
    def __init__(self, vm):
        self.vm = vm
        self.pending = bytearray()

    def send(self, line):
        data = line.encode() + b"\r"
        # A UART has a much smaller input buffer than a host pipe.
        for i in range(0, len(data), 64):
            self.vm.stdin.write(data[i:i + 64])
            self.vm.stdin.flush()
            time.sleep(0.02)

    def expect(self, marker, seconds):
        end = time.monotonic() + seconds
        while True:
            # A UART read can end between any two digits of the line number.
            # Return earlier milestones first, even when a failure shares a read.
            failure = re.search(rb"QA_FAILED_([0-9]+)[\r\n]", self.pending)
            pos = self.pending.find(marker)
            if failure and (pos < 0 or failure.start() < pos):
                raise AssertionError(f"guest check failed on line {failure[1].decode()}")
            if pos >= 0:
                pos += len(marker)
                matched = self.pending[:pos]
                del self.pending[:pos]
                return matched
            remaining = end - time.monotonic()
            if remaining <= 0 or not select.select([self.vm.stdout], [], [], remaining)[0]:
                raise AssertionError(f"timed out waiting for {marker!r}")
            data = os.read(self.vm.stdout.fileno(), 8192)
            if not data:
                raise AssertionError(f"VM stopped before {marker!r}")
            self.pending.extend(data)


class ConsoleTest(unittest.TestCase):
    def test_serial_failure_reports_the_complete_line_number_only(self):
        for packets in ([b"ready\nQA_FAILED_", b"1", b"23\r\n"], [b"ready\nQA_FAILED_123\n"]):
            console = Console(SimpleNamespace(stdout=SimpleNamespace(fileno=lambda: 1)))
            with patch.object(select, "select", return_value=([1], [], [])), \
                    patch.object(os, "read", side_effect=packets):
                self.assertEqual(console.expect(b"ready", 1), b"ready")
                with self.assertRaisesRegex(AssertionError, "^guest check failed on line 123$"):
                    console.expect(b"done", 1)


@contextmanager
def boot(work, live):
    accel = "hvf" if platform.system() == "Darwin" else "kvm"
    cmd = [
        "qemu-system-aarch64", "-machine", f"virt,accel={accel},gic-version=3",
        "-cpu", "host", "-smp", "3", "-m", "3584", "-no-reboot",
        "-display", "none", "-monitor", "none", "-serial", "stdio", "-nic", "none",
        "-drive", "if=pflash,format=raw,readonly=on,file=code.fd",
        "-drive", "if=pflash,format=raw,file=vars.fd",
        "-drive", "if=virtio,format=qcow2,file=blank.qcow2",
        "-device", "virtio-gpu-pci", "-device", "virtio-keyboard-pci",
        "-device", "virtio-mouse-pci", "-device", "virtio-rng-pci",
    ]
    if live:
        cmd.extend([
            "-kernel", "vmlinuz-linux", "-initrd", "initramfs-linux.img",
            "-append", ("archisobasedir=finn archisolabel=FINNOS cow_spacesize=25% "
                        "console=ttyAMA0,115200 console=tty0 systemd.firstboot=off quiet "
                        "plymouth.ignore-serial-consoles finn.test_disk=disposable"),
            "-drive", "if=virtio,format=raw,media=cdrom,readonly=on,file=live.iso",
        ])
    with subprocess.Popen(cmd, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as vm:
        try:
            yield Console(vm)
        finally:
            if vm.poll() is None:
                vm.terminate()
                try:
                    vm.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    vm.kill()
                    vm.wait()


def check_new_accounts(disk, password):
    # Keep credentials off the command line and out of test failures.
    disk.send("finn")
    disk.expect(b": ", 30)
    disk.send(password)
    disk.send("stty -echo; exec env PS1='qa''> ' TERM=dumb HISTFILE=/dev/null "
              "/bin/bash --noprofile --norc -i")
    disk.expect(b"qa> ", 60)
    disk.send("umask 077; cat >accounts.bash <<'ACCOUNTS'")
    for line in r"""
trap 'echo "QA_FAILED_$LINENO"' ERR
umask 077
cd "$(mktemp -d -p /run)"
tool=/usr/local/libexec/finn-accounts
touch empty
"$tool" create --username anna --full-name Anna --password-file "$PWD/empty" --role standard --avatar-color green >/dev/null
printf 'Leo\tleo\tstandard\n' >class.tsv
"$tool" import --file "$PWD/class.tsv" >/dev/null
for name in anna leo; do
    file=/home/$name/.config/finn/settings
    test "$(stat -c %U "$file")" = "$name"
    test "$(stat -c %a "$file")" = 600
    grep -Fxq kb_layout=de "$file"
    grep -Fxq reduced_motion=1 "$file"
    grep -Fxq text_scale=1.1 "$file"
done
grep -Fxq avatar_color=green /home/anna/.config/finn/settings
grep -Fxq avatar_color=blue /home/leo/.config/finn/settings
if grep -Fqw 'finn.slot=a' /proc/cmdline; then
    mountpoint -q /home
    test /home/anna -ef /data/home/anna
    test /home/leo -ef /data/home/leo
    echo QA_SHARED_HOME
fi
echo QA_ACCOUNTS_OK
ACCOUNTS
""".strip().splitlines():
        disk.send(line)
    disk.expect(b"qa> ", 30)
    disk.send("sudo -S -p QA_SUDO bash -e accounts.bash")
    disk.expect(b"QA_SUDO", 20)
    disk.send(password)
    result = disk.expect(b"qa> ", 60)
    if b"QA_ACCOUNTS_OK" not in result:
        raise AssertionError("new local accounts did not inherit the managed profile")
    if os.environ.get("FINN_MANAGED_AB") == "1" and b"QA_SHARED_HOME" not in result:
        raise AssertionError("new accounts were not created on FINNOS_DATA")


class ManagedVM(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("FINN_MANAGED_ARM_ISO"), "requires an ARM64 installer ISO")
    def test_offline_install_and_boot(self):
        self.assertIn(platform.machine(), ("arm64", "aarch64"))
        iso = Path(os.environ["FINN_MANAGED_ARM_ISO"]).resolve(strict=True)
        self.assertTrue(iso.is_file())
        firmware = Path(os.environ.get("FINN_ARM_FIRMWARE", "/opt/homebrew/share/qemu"))
        with tempfile.TemporaryDirectory(prefix="finn-managed-") as directory:
            work = Path(directory)
            (work / "live.iso").symlink_to(iso)
            (work / "code.fd").symlink_to((firmware / "edk2-aarch64-code.fd").resolve(strict=True))
            shutil.copyfile(firmware / "edk2-arm-vars.fd", work / "vars.fd")
            for item in ("vmlinuz-linux", "initramfs-linux.img"):
                with (work / item).open("xb") as out:
                    subprocess.run(["bsdtar", "-xOf", iso, "finn/boot/aarch64/" + item],
                                   stdout=out, check=True)
                self.assertGreater((work / item).stat().st_size, 0)
            subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", "blank.qcow2", "26G"],
                           cwd=work, check=True)
            with boot(work, True) as live:
                live.expect(b"finnos# ", 180)
                live.send("stty -echo; exec env PS1='qa''> ' TERM=dumb HISTFILE=/dev/null "
                          "/bin/bash --noprofile --norc -i")
                live.expect(b"qa> ", 20)
                guest = Path(__file__).parent / "managed_vm/guest.bash"
                payload = base64.b64encode(guest.read_bytes()).decode()
                live.send("base64 -d >/run/qa.bash <<'PAYLOAD'")
                for i in range(0, len(payload), 256):
                    live.send(payload[i:i + 256])
                live.send("PAYLOAD")
                live.expect(b"qa> ", 20)
                layout = " ab" if os.environ.get("FINN_MANAGED_AB") == "1" else ""
                live.send("bash /run/qa.bash" + layout)
                live.expect(b"QA_NEED_PASSWORD", 30)
                password = secrets.token_hex(16)
                live.send(password)
                live.expect(b"QA_PREFLIGHT_OK", 60)
                result = live.expect(b"QA_INSTALLED", 900)
                for marker in (b"FINN_INSTALL_COMPLETE", b"SHELL=prebuilt-installed", b"SERIAL=console"):
                    self.assertTrue(marker in result, marker.decode())
                live.send("poweroff")
                self.assertEqual(live.vm.wait(timeout=90), 0)
            # The installed ESP and disk must boot without the ISO or an injected kernel.
            with boot(work, False) as disk:
                disk.expect(b"desk-01 login: ", 180)
                check_new_accounts(disk, password)


if __name__ == "__main__":
    unittest.main()
