"""ISO target-architecture and QEMU boot checks.

The tests in this file are in three layers:

  * the profile tests, which need nothing but the tree and a fake mkarchiso;
  * the early initramfs check, which uses bsdtar on a built x86_64 ISO;
  * the QEMU tests, which are skipped unless FINNOS_ISO names a built
    image. The boot-to-installer test runs on every ISO build; the full
    install test is opt-in through FINNOS_FULL_INSTALL=1 because it
    deploys the full offline system and boots the new disk.

The guest has no network interface. Only the local serial log supplies
evidence of the installer and the first boot.
"""

import os
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ISO = os.environ.get("FINNOS_ISO", "")
QEMU = shutil.which("qemu-system-x86_64")
XORRISO = shutil.which("xorriso")
BSDTAR = shutil.which("bsdtar")


@unittest.skipUnless(ISO and BSDTAR, "set FINNOS_ISO and install bsdtar")
class InitramfsTest(unittest.TestCase):
    def test_early_cpu_updates(self):
        # Boot entries and signed images use one initramfs. A vendor image
        # elsewhere on the disc cannot reach the kernel's early loader.
        with tempfile.TemporaryFile(buffering=0) as initrd:
            subprocess.run([BSDTAR, "-xOf", ISO, "finn/boot/x86_64/initramfs-linux.img"],
                           check=True, stdout=initrd)
            initrd.seek(0)
            self.assertEqual(initrd.read(6), b"070701")
            for vendor in ("GenuineIntel", "AuthenticAMD"):
                with self.subTest(vendor=vendor):
                    initrd.seek(0)
                    result = subprocess.run(
                        [BSDTAR, "-xOf", "-", f"kernel/x86/microcode/{vendor}.bin"],
                        stdin=initrd, capture_output=True)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertTrue(result.stdout)


class X86BootBuildTest(unittest.TestCase):

    def test_native_profiles_follow_requested_arch_and_stage_uefi_entries(self):
        with tempfile.TemporaryDirectory() as temp:
            tools = os.path.join(temp, "tools")
            os.makedirs(tools)
            capture = os.path.join(temp, "profile.txt")

            fake_id = os.path.join(tools, "id")
            with open(fake_id, "w", encoding="utf-8") as handle:
                handle.write(
                    "#!/bin/sh\n"
                    "if [ \"$1\" = \"-u\" ]; then echo 0; exit 0; fi\n"
                    "exec /usr/bin/id \"$@\"\n"
                )
            os.chmod(fake_id, 0o755)

            fake_mkarchiso = os.path.join(tools, "mkarchiso")
            with open(fake_mkarchiso, "w", encoding="utf-8") as handle:
                handle.write(
                    "#!/bin/bash\n"
                    "set -euo pipefail\n"
                    "profile=''\n"
                    "out=''\n"
                    "while [ \"$#\" -gt 0 ]; do\n"
                    "  case \"$1\" in\n"
                    "    -o) out=\"$2\"; shift 2 ;;\n"
                    "    *) profile=\"$1\"; shift ;;\n"
                    "  esac\n"
                    "done\n"
                    "source \"$profile/profiledef.sh\"\n"
                    "{\n"
                    "  printf 'arch=%s\\n' \"$arch\"\n"
                    "  printf 'pacman_conf=%s\\n' \"$pacman_conf\"\n"
                    "  printf 'bootmodes=%s\\n' \"${bootmodes[*]}\"\n"
                    "  for package in archiso mkinitcpio-archiso syslinux; do\n"
                    "    if grep -qx \"$package\" \"$profile/packages.$arch\"; then\n"
                    "      printf '%s=present\\n' \"$package\"\n"
                    "    else\n"
                    "      printf '%s=absent\\n' \"$package\"\n"
                    "    fi\n"
                    "  done\n"
                    "  for path in efiboot/loader/loader.conf \\\n"
                    "      efiboot/loader/entries/01-finnos-install.conf \\\n"
                    "      efiboot/loader/entries/02-finnos-live.conf; do\n"
                    "    if [ -f \"$profile/$path\" ]; then\n"
                    "      printf '%s=present\\n' \"$path\"\n"
                    "    else\n"
                    "      printf '%s=missing\\n' \"$path\"\n"
                    "    fi\n"
                    "  done\n"
                    "  for path in \"$profile\"/efiboot/loader/entries/*.conf; do\n"
                    "    if grep -q \"/finn/boot/$arch/\" \"$path\"; then\n"
                    "      printf '%s=matching-arch\\n' \"$(basename \"$path\")\"\n"
                    "    fi\n"
                    "  done\n"
                    "} > \"$FINN_CAPTURE\"\n"
                    "mkdir -p \"$out\"\n"
                    "printf 'mock ISO\\n' > \"$out/finnos.iso\"\n"
                )
            os.chmod(fake_mkarchiso, 0o755)

            env = os.environ.copy()
            env["PATH"] = tools + os.pathsep + env.get("PATH", "")
            env["FINN_CAPTURE"] = capture
            env["FINN_SKIP_LIVE_SUITE"] = "1"
            env["FINN_REQUIRE_LIVE_RECOVERY"] = "0"
            env["FINN_SKIP_HOMEBREW"] = "1"

            for target_arch in ("x86_64", "aarch64"):
                with self.subTest(target_arch=target_arch):
                    output = os.path.join(temp, "finnos-{}.iso".format(target_arch))
                    result = subprocess.run(
                        [
                            os.path.join(ROOT, "base", "mkfinniso"),
                            "--mode=native",
                            "--arch={}".format(target_arch),
                            output,
                        ],
                        cwd=ROOT,
                        env=env,
                        text=True,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        check=False,
                    )

                    self.assertEqual(
                        result.returncode, 0, result.stdout + result.stderr
                    )
                    with open(capture, "r", encoding="utf-8") as handle:
                        profile = handle.read()
                    self.assertIn("Live suite skipped (FINN_SKIP_LIVE_SUITE=1)", result.stdout)
                    self.assertIn("arch={}".format(target_arch), profile)
                    self.assertIn("pacman_conf=pacman.conf", profile)
                    self.assertIn("archiso=present", profile)
                    self.assertIn("mkinitcpio-archiso=present", profile)
                    if target_arch == "x86_64":
                        self.assertIn(
                            "bootmodes=bios.syslinux uefi.systemd-boot", profile
                        )
                        self.assertIn("syslinux=present", profile)
                        self.assertIn(
                            "It boots: BIOS (syslinux) and UEFI (systemd-boot)",
                            result.stdout,
                        )
                    else:
                        self.assertIn("bootmodes=uefi.systemd-boot", profile)
                        self.assertIn("syslinux=absent", profile)
                        self.assertIn("It boots: UEFI (systemd-boot)", result.stdout)
                    self.assertIn("efiboot/loader/loader.conf=present", profile)
                    for entry in (
                        "01-finnos-install.conf",
                        "02-finnos-live.conf",
                    ):
                        self.assertIn(
                            "efiboot/loader/entries/{}=present".format(entry),
                            profile,
                        )
                        self.assertIn("{}=matching-arch".format(entry), profile)
                    self.assertTrue(os.path.isfile(output))

    def test_native_profile_stages_homebrew_and_registers_file_permissions(self):
        """base/mkfinniso stages Homebrew into profile/airootfs and registers its
        executables in profiledef.sh so mkarchiso preserves +x bits."""
        with tempfile.TemporaryDirectory() as temp:
            tools = os.path.join(temp, "tools")
            os.makedirs(tools)
            capture = os.path.join(temp, "brew-profile.txt")

            fake_brew = os.path.join(temp, "fake-brew")
            os.makedirs(os.path.join(fake_brew, "bin"), exist_ok=True)
            os.makedirs(os.path.join(fake_brew, "Library", "Homebrew"), exist_ok=True)
            with open(os.path.join(fake_brew, "bin", "brew"), "w", encoding="utf-8") as handle:
                handle.write("#!/bin/sh\necho 'Homebrew 4.x (staged)'\n")
            os.chmod(os.path.join(fake_brew, "bin", "brew"), 0o755)
            with open(os.path.join(fake_brew, "Library", "Homebrew", "brew.sh"), "w", encoding="utf-8") as handle:
                handle.write("#!/bin/bash\nexit 0\n")
            os.chmod(os.path.join(fake_brew, "Library", "Homebrew", "brew.sh"), 0o755)

            fake_id = os.path.join(tools, "id")
            with open(fake_id, "w", encoding="utf-8") as handle:
                handle.write(
                    "#!/bin/sh\n"
                    "if [ \"$1\" = \"-u\" ]; then echo 0; exit 0; fi\n"
                    "exec /usr/bin/id \"$@\"\n"
                )
            os.chmod(fake_id, 0o755)

            fake_mkarchiso = os.path.join(tools, "mkarchiso")
            with open(fake_mkarchiso, "w", encoding="utf-8") as handle:
                handle.write(
                    "#!/bin/bash\n"
                    "set -euo pipefail\n"
                    "profile=''\n"
                    "out=''\n"
                    "while [ \"$#\" -gt 0 ]; do\n"
                    "  case \"$1\" in\n"
                    "    -o) out=\"$2\"; shift 2 ;;\n"
                    "    *) profile=\"$1\"; shift ;;\n"
                    "  esac\n"
                    "done\n"
                    "source \"$profile/profiledef.sh\"\n"
                    "{\n"
                    "  test -L \"$profile/airootfs/home/linuxbrew/.linuxbrew/bin/brew\" && echo 'brew_link=present'\n"
                    "  test -f \"$profile/airootfs/etc/profile.d/homebrew.sh\" && echo 'brew_profile=present'\n"
                    "  grep -qF 'file_permissions[\"/home/linuxbrew/.linuxbrew/Homebrew/bin/brew\"]=\"0:0:755\"' \"$profile/profiledef.sh\" && echo 'perm_brew=0:0:755'\n"
                    "  grep -qF 'file_permissions[\"/home/linuxbrew/.linuxbrew/Homebrew/Library/Homebrew/brew.sh\"]=\"0:0:755\"' \"$profile/profiledef.sh\" && echo 'perm_brew_sh=0:0:755'\n"
                    "} > \"$FINN_CAPTURE\"\n"
                    "mkdir -p \"$out\"\n"
                    "printf 'mock ISO\\n' > \"$out/finnos.iso\"\n"
                )
            os.chmod(fake_mkarchiso, 0o755)

            env = os.environ.copy()
            env["PATH"] = tools + os.pathsep + env.get("PATH", "")
            env["FINN_CAPTURE"] = capture
            env["FINN_SKIP_LIVE_SUITE"] = "1"
            env["FINN_REQUIRE_LIVE_RECOVERY"] = "0"
            env["FINN_HOMEBREW_SRC"] = fake_brew
            env["FINN_REQUIRE_HOMEBREW"] = "1"
            output = os.path.join(temp, "finnos-x86_64.iso")

            result = subprocess.run(
                [
                    os.path.join(ROOT, "base", "mkfinniso"),
                    "--mode=native",
                    "--arch=x86_64",
                    output,
                ],
                cwd=ROOT,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            with open(capture, "r", encoding="utf-8") as handle:
                captured = handle.read()
            self.assertIn("brew_link=present", captured)
            self.assertIn("brew_profile=present", captured)
            self.assertIn("perm_brew=0:0:755", captured)
            self.assertIn("perm_brew_sh=0:0:755", captured)


def read_packages(architecture):
    path = os.path.join(ROOT, "base", "packages." + architecture)
    with open(path, "r", encoding="utf-8") as handle:
        return {
            line.strip()
            for line in handle
            if line.strip() and not line.lstrip().startswith("#")
        }


class PackageListTest(unittest.TestCase):
    """The hardware set is the difference between a machine that draws and
    one that boots to a console. Both lists are checked against what their
    architecture can actually resolve."""

    def test_x86_64_carries_the_hardware_stack(self):
        packages = read_packages("x86_64")
        self.assertTrue({
            "linux-firmware", "intel-ucode", "amd-ucode", "mesa", "libglvnd",
            "vulkan-intel", "lib32-mesa", "lib32-vulkan-icd-loader",
            "lib32-vulkan-intel", "wine", "winetricks", "wine-mono",
            "wine-gecko", "pipewire", "pipewire-pulse", "wireplumber",
            "bluez", "bluez-utils", "jq", "zstd",
        }.issubset(packages))

    def test_aarch64_is_honest_about_what_arm_does_not_have(self):
        packages = read_packages("aarch64")
        self.assertTrue({
            "linux-firmware", "mesa", "libglvnd", "pipewire",
            "pipewire-pulse", "wireplumber", "bluez", "bluez-utils",
            "jq", "zstd",
        }.issubset(packages))
        self.assertFalse({
            "wine", "winetricks", "wine-mono", "wine-gecko", "vulkan-intel",
            "lib32-mesa", "lib32-vulkan-icd-loader", "lib32-vulkan-intel",
        } & packages)

    def test_neither_list_names_a_package_twice(self):
        for architecture in ("x86_64", "aarch64"):
            with self.subTest(architecture=architecture):
                path = os.path.join(ROOT, "base", "packages." + architecture)
                with open(path, "r", encoding="utf-8") as handle:
                    names = [
                        line.strip()
                        for line in handle
                        if line.strip() and not line.lstrip().startswith("#")
                    ]
                self.assertEqual(len(names), len(set(names)), path)

    def test_multilib_is_wired_into_every_pacman_writer(self):
        for path in (
            os.path.join(ROOT, "base", "setup.sh"),
            os.path.join(ROOT, "vm", "finn-install.sh"),
            os.path.join(ROOT, "vm", "finn-chroot.sh"),
        ):
            with self.subTest(path=path):
                with open(path, "r", encoding="utf-8") as handle:
                    self.assertIn("pacman.multilib.conf", handle.read())


# ---------------------------------------------------------------------------
# QEMU
# ---------------------------------------------------------------------------


def serial_text(path):
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            return handle.read()
    except OSError:
        return ""


def wait_for_serial(path, needle, timeout, process=None):
    """Wait for a line the installed machine prints on its own console."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if needle in serial_text(path):
            return True
        if process is not None and process.poll() is not None:
            return False
        time.sleep(1)
    return False


def wait_for_installer(serial, timeout, process=None):
    """The Recovery startup message alone does not prove the serial installer ran."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        text = serial_text(serial)
        if "FINN_INSTALL_FAILED" in text:
            return False
        if ("Disk to install onto" in text or "payload found in the live root" in text) and (
            os.environ.get("FINN_REQUIRE_LIVE_RECOVERY") != "1"
            or "FinnOS Recovery Mode: starting recovery-mode" in text
        ):
            return True
        if process is not None and process.poll() is not None:
            return False
        time.sleep(1)
    return False


def ovmf_pair():
    code = os.environ.get("OVMF_CODE")
    variables = os.environ.get("OVMF_VARS")
    if code and variables and os.path.isfile(code) and os.path.isfile(variables):
        return code, variables
    for code, variables in (
        ("/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd"),
        ("/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/OVMF/OVMF_VARS.fd"),
        ("/usr/share/edk2/ovmf/OVMF_CODE.fd", "/usr/share/edk2/ovmf/OVMF_VARS.fd"),
        ("/usr/share/edk2/x64/OVMF_CODE.fd", "/usr/share/edk2/x64/OVMF_VARS.fd"),
    ):
        if os.path.isfile(code) and os.path.isfile(variables):
            return code, variables
    if QEMU:
        firmware = os.path.join(os.path.dirname(os.path.dirname(QEMU)), "share", "qemu")
        code = os.path.join(firmware, "edk2-x86_64-code.fd")
        variables = os.path.join(firmware, "edk2-i386-vars.fd")
        if os.path.isfile(code) and os.path.isfile(variables):
            return code, variables
    return None


def extract_boot_file(iso, source, destination):
    if XORRISO:
        subprocess.run([XORRISO, "-osirrox", "on", "-indev", iso, "-extract", source, destination],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    else:
        with open(destination, "xb") as output:
            subprocess.run([BSDTAR, "-xOf", iso, source.lstrip("/")], stdout=output, check=True)
    if not os.path.getsize(destination):
        raise ValueError(f"empty boot file {source}")


def launch(iso, work, extra=(), uefi=False, boot="d", cdrom=True):
    serial = os.path.join(work, "serial.log")
    command = [
        QEMU,
        "-machine", "q35",
        "-m", "2048",
        "-smp", "2",
        *(["-cdrom", iso] if cdrom else []),
        "-boot", "order=" + boot,
        "-nic", "none",
        "-display", "none",
        "-serial", "file:" + serial,
        "-monitor", "none",
        "-no-reboot",
        *extra,
    ]
    if uefi:
        pair = ovmf_pair()
        if pair is None:
            return None, None, None
        code, template = pair
        variables = os.path.join(work, "OVMF_VARS.fd")
        # A disk-only reboot must see the boot entries the installer wrote.
        if not os.path.exists(variables):
            shutil.copyfile(template, variables)
        command += [
            "-drive", "if=pflash,format=raw,readonly=on,file=" + code,
            "-drive", "if=pflash,format=raw,file=" + variables,
        ]
    with open(os.path.join(work, "qemu.log"), "wb") as diagnostics:
        process = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=diagnostics)
    return process, serial, command


def stop(process):
    if process is None:
        return
    process.terminate()
    try:
        process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=15)


def tail(path, lines=40):
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            return "".join(handle.readlines()[-lines:])
    except OSError:
        return ""


class QemuHarnessTest(unittest.TestCase):
    def test_disk_reboot_keeps_guest_firmware_state_without_network_or_iso(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(subprocess, "Popen") as start:
            work = Path(temp)
            template = work / "template.fd"
            template.write_bytes(b"firmware defaults")
            code = work / "code.fd"
            code.touch()
            variables = work / "OVMF_VARS.fd"
            with patch.dict(os.environ, OVMF_CODE=str(code), OVMF_VARS=str(template)):
                _, _, install = launch("test.iso", temp, uefi=True)
                self.assertEqual(variables.read_bytes(), template.read_bytes())
                variables.write_bytes(b"installed boot entry")
                _, _, reboot = launch("test.iso", temp, uefi=True, boot="c", cdrom=False)
            self.assertEqual(start.call_count, 2)
            self.assertEqual(variables.read_bytes(), b"installed boot entry")
            self.assertEqual(template.read_bytes(), b"firmware defaults")
            self.assertIn("test.iso", install)
            self.assertNotIn("test.iso", reboot)
            for command in (install, reboot):
                self.assertEqual(command[command.index("-nic") + 1], "none")
                self.assertNotIn("-netdev", command)

    def test_serial_success_requires_guest_evidence_and_rejects_failure(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, FINN_REQUIRE_LIVE_RECOVERY="1"):
            serial = Path(temp) / "serial"
            recovery = "FinnOS Recovery Mode: starting recovery-mode\n"
            prompt = "Disk to install onto"
            exited = Mock()
            exited.poll.return_value = 0
            for body, accepted in ((recovery, False), (prompt, False), (recovery + prompt, True),
                                   (recovery + prompt + "\nFINN_INSTALL_FAILED", False)):
                serial.write_text(body)
                self.assertEqual(wait_for_installer(serial, 1, exited), accepted)


@unittest.skipUnless(
    ISO and os.path.isfile(ISO) and QEMU,
    "set FINNOS_ISO to a built ISO and install qemu-system-x86_64",
)
class QemuBootTest(unittest.TestCase):
    """Boot the real ISO through firmware and wait for the installer.

    The default install entry names no disk, so finn-install asks for one.
    That question reaching the serial console proves the whole chain ran:
    firmware, boot loader, kernel, initramfs, live root, autologin and
    finn-install. Firmware can prefer the optical entry even on removable
    disks. Checking the appended EFI partition requires a separate boot.
    """

    def boot(self, uefi):
        if uefi and ovmf_pair() is None:
            self.skipTest("no OVMF firmware; install ovmf for the UEFI check")
        timeout = int(os.environ.get("FINNOS_QEMU_TIMEOUT", "900"))
        work = tempfile.mkdtemp(prefix="finnos-qemu-")
        process = None
        try:
            process, serial, command = launch(ISO, work, uefi=uefi)
            self.assertIsNotNone(process, " ".join(command or []))
            found = wait_for_installer(serial, timeout, process)
            if not found:
                self.fail(
                    "the guest did not reach the installer within {}s\n"
                    "command: {}\n"
                    "QEMU:\n{}\nserial:\n{}".format(
                        timeout,
                        " ".join(command),
                        tail(os.path.join(work, "qemu.log")),
                        tail(serial, 120),
                    )
                )
        finally:
            stop(process)
            shutil.rmtree(work, ignore_errors=True)

    def test_bios_boots_to_the_installer(self):
        self.boot(uefi=False)

    def test_uefi_boots_to_the_installer(self):
        self.boot(uefi=True)


@unittest.skipUnless(
    ISO and os.path.isfile(ISO) and QEMU and (XORRISO or BSDTAR) and
    os.environ.get("FINNOS_FULL_INSTALL") == "1",
    "set FINNOS_ISO and FINNOS_FULL_INSTALL=1, with qemu and xorriso or bsdtar",
)
class QemuFullInstallTest(unittest.TestCase):
    """An unattended install onto a real disk image.

    This exercises the offline payload and the installer's checks (the binaries,
    the enabled units, the boot entry and the hardware packages on the
    disk), then detaches the ISO and boots the disk it wrote. The installer
    ran with a serial console, so the installed GRUB entry keeps ttyS0 and
    the login prompt is visible there. A QEMU GPU is still not the
    OptiPlex's GPU; the desktop itself remains the manual check.
    """

    def _run_disk_install(self, *, uefi=False, ab_slots=False):
        if uefi and ovmf_pair() is None:
            self.skipTest("no OVMF firmware; install ovmf for the UEFI install check")
        timeout = int(os.environ.get("FINNOS_QEMU_TIMEOUT", "3600"))
        work = tempfile.mkdtemp(prefix="finnos-install-")
        process = None
        try:
            disk = os.path.join(work, "disk.img")
            disk_gb = 32 if ab_slots else 24
            with open(disk, "wb") as handle:
                handle.truncate(disk_gb * 1024 ** 3)
            kernel = os.path.join(work, "vmlinuz-linux")
            initramfs = os.path.join(work, "initramfs-linux.img")
            for source, destination in (
                ("/finn/boot/x86_64/vmlinuz-linux", kernel),
                ("/finn/boot/x86_64/initramfs-linux.img", initramfs),
            ):
                extract_boot_file(ISO, source, destination)
            ab_flag = " finn.ab" if ab_slots else ""
            extra = [
                "-drive", "file=" + disk + ",if=virtio,format=raw",
                "-kernel", kernel,
                "-initrd", initramfs,
                "-append", (
                    "archisobasedir=finn archisodevice=/dev/sr0 "
                    "console=ttyS0 systemd.firstboot=off "
                    "finn.install finn.disk=/dev/vda" + ab_flag + " finn.yes"
                ),
            ]
            process, serial, command = launch(ISO, work, extra=extra, uefi=uefi)
            self.assertIsNotNone(process, " ".join(command or []))
            deadline = time.monotonic() + timeout
            complete = False
            while time.monotonic() < deadline:
                serial_out = serial_text(serial)
                if "FINN_INSTALL_COMPLETE" in serial_out:
                    complete = True
                    break
                if "FINN_INSTALL_FAILED" in serial_out:
                    break
                if process is not None and process.poll() is not None:
                    break
                time.sleep(1)
            serial_out = serial_text(serial)
            self.assertTrue(
                complete,
                "the unattended install did not complete within {}s\n"
                "QEMU:\n{}\nserial:\n{}".format(
                    timeout, tail(os.path.join(work, "qemu.log")), tail(serial, 80)
                ),
            )
            self.assertIn("FINN_CHROOT_COMPLETE", serial_out)
            self.assertIn("HARDWARE=", serial_out)
            self.assertNotIn("FINN_INSTALL_FAILED", serial_out)
            self.assertEqual(serial_out.count("FINN_INSTALL_COMPLETE"), 1)

            # The install wrote a disk; booting it is the other half of the
            # claim. The ISO is detached so a disk that does not boot cannot
            # quietly fall back to the live medium and look successful. The
            # installer was driven over ttyS0, so the installed boot entry
            # carries that console and the login prompt is the proof.
            stop(process)
            process = None
            try:
                os.unlink(serial)
            except OSError:
                pass
            reboot_timeout = int(
                os.environ.get("FINNOS_REBOOT_TIMEOUT", "600"))
            process, serial, command = launch(
                ISO, work,
                extra=["-drive", "file=" + disk + ",if=virtio,format=raw"],
                uefi=uefi, boot="c", cdrom=False,
            )
            self.assertIsNotNone(process, " ".join(command or []))
            booted = wait_for_serial(
                serial, "finnos login:", reboot_timeout, process)
            self.assertTrue(
                booted,
                "the installed disk did not reach a login prompt within {}s\n"
                "command: {}\nQEMU:\n{}\nserial:\n{}".format(
                    reboot_timeout, " ".join(command), tail(os.path.join(work, "qemu.log")), tail(serial, 80)
                ),
            )
        finally:
            stop(process)
            shutil.rmtree(work, ignore_errors=True)

    def test_installer_completes_on_a_disk(self):
        self._run_disk_install(uefi=False, ab_slots=False)

    def test_uefi_ab_installer_completes_on_a_disk(self):
        self._run_disk_install(uefi=True, ab_slots=True)

    def test_bios_ab_installer_completes_on_a_disk(self):
        self._run_disk_install(uefi=False, ab_slots=True)


if __name__ == "__main__":
    unittest.main()
