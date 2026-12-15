"""Virtual keyboard and LED checks, only for vm/test-apple-silicon-boot.py."""

import fcntl
import grp
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import time


def log(message):
    with open("/dev/hvc0", "a") as console:
        print("FINN-QA", message, file=console)


def check(condition, message):
    if not condition:
        raise RuntimeError(message)
    log(message)


def press(device, key, value):
    for kind, code, state in ((1, key, value), (0, 0, 0)):  # EV_KEY, SYN_REPORT
        os.write(device, struct.pack("llHHi", 0, 0, kind, code, state))
    time.sleep(0.13)


def click(device, code):
    press(device, code, 1)
    press(device, code, 0)


def eventually(predicate, message, seconds=4):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if predicate():
            log(message)
            return
        time.sleep(0.1)
    raise RuntimeError(message)


def active(service):
    return subprocess.run(["systemctl", "is-active", "--quiet", service]).returncode == 0


def check_driver_aliases(modules, boards):
    # This checks the installed module index without probing physical hardware.
    aliases = set((modules / "modules.alias").read_text().splitlines())
    storage = keyboards = lights = 0
    for key, record in boards.items():
        tree = modules / "dtbs/apple" / (key + ".dtb")
        if hashlib.sha256(tree.read_bytes()).hexdigest() != record["sha256"]:
            raise RuntimeError(f"The installed {key} differs from its boot bundle")
        drivers = record["drivers"]
        for driver, names in drivers.items():
            if not any(f"alias of:N*T*C{name} {driver}" in aliases for name in names):
                raise RuntimeError(f"No {driver} binding for {key} in the running kernel")
        storage += "nvme_apple" in drivers
        keyboards += "dockchannel_hid" in drivers or "spi_hid_apple_of" in drivers
        lights += "leds_pwm" in drivers and "pwm_apple" in drivers
    log(f"Matched {len(boards)} installed trees and aliases for {storage} storage controllers, "
        f"{keyboards} internal keyboards and {lights} keyboard lights")


def kernel_tests():
    # Restrict explicit probes to test modules and the same display and
    # camera drivers the image normally loads. The guest has no Apple devices.
    modules = (
        "dockchannel-hid-protocol-test", "hid-magicmouse-haptic-test", "hid-magicmouse-mtp-test",
        "appledrm", "panel-notch-test", "dcp-backlight-test", "dcp-m4-frame-test",
        "dcp-announce-test", "dcp-fabric-test", "dcp-scale-test", "dcp-indicator-test",
        "dcp-m4-ioreport-test", "dcp-cec-test", "afk-service-test", "afk-test", "iomfb-state-test",
        "dwc3-apple-state-test", "pcie-apple-t8140-bootstrap-test", "spi-apple-qspi-policy-test",
        "apple-jpeg-test", "apple-prores-test", "apple-scaler-test", "apple-isp", "isp-ipc-layout-test",
        "pmp-dram-test", "pmp-report-test", "pmp-floor-gov-test", "pmp-ane-test",
        "apple-pmp-policy-test", "apple-soc-edac-test", "t8132-platform-test", "adt-sysfs-test",
    )
    for module in modules:
        subprocess.run(["modprobe", module], check=True, timeout=45)
    root = Path("/sys/kernel/debug/kunit")
    required = {"dockchannel-hid-protocol", "hid-magicmouse-haptic", "hid-magicmouse-mtp",
                "apple-panel-notch", "apple-dcp-backlight", "apple-dcp-m4-frame",
                "apple-drm-boot-display", "apple-dcp-iboot-drm", "apple-av-audio-lifetime",
                "apple-isp-ipc-layout", "apple-t8152-atc", "dwc3_apple_state", "apple-pmp-report"}
    prefixes = ("apple-", "apple_", "dcp-", "dcp_", "dwc3-apple-", "phy-apple-", "phy_apple_",
                "spi-apple-", "iomfb_", "pmp-floor-", "t8152-")
    suites = required | {p.name for p in root.iterdir() if p.name.startswith(prefixes)}
    total = skipped = 0
    for name in sorted(suites):
        result = (root / name / "results").read_text()
        cases = re.findall(r"^    ok \d+ [^\n]*$", result, re.M)
        count = sum("# SKIP" not in line for line in cases)
        if (re.search(r"^\s*not ok ", result, re.M)
                or not re.search(r"^ok 1 " + re.escape(name) + r"(?: # SKIP.*)?$", result, re.M)):
            raise RuntimeError(f"KUnit {name} failed, see {result[-180:]}")
        if name == "apple-t8132-platform" and "SKIP requires the J713/J715 legacy-loader fixture" in result:
            log(f"KUnit {name} skipped, QEMU has no J713/J715 legacy-loader fixture")
            skipped += 1
            continue
        if not count or count != len(cases):
            raise RuntimeError(f"KUnit {name} missing or skipped cases")
        total += count
        log(f"KUnit {name} passed {count}")
    messages = subprocess.check_output(["dmesg", "--notime"], text=True, errors="replace")
    warning = re.search(r"^(?:WARNING: |BUG: |Oops: ).*$", messages, re.M)
    if warning:
        raise RuntimeError(f"Kernel diagnostic during driver tests: {warning[0][:160]}")
    check(not Path("/sys/module/apple_sep").exists(),
          f"{total} kernel tests passed, {skipped} skipped, SEP inactive")


def run():
    if (subprocess.getoutput("systemd-detect-virt --vm") not in ("qemu", "kvm")
            or "systemd.wants=qa.service" not in Path("/proc/cmdline").read_text()):
        raise RuntimeError("This fixture requires the FinnOS QEMU test guest")
    time.sleep(6)  # Allow cold-plugged devices and user services to settle.
    check(os.sysconf("SC_PAGESIZE") == 16384, "16 KiB pages")
    eventually(lambda: active("finn-comp"), "compositor active", 40)
    eventually(lambda: active("NetworkManager"), "network manager active", 20)
    dns = Path("/etc/resolv.conf")
    check(dns.is_symlink() and dns.resolve() == Path("/run/NetworkManager/resolv.conf"),
          "DNS follows the guest network manager")
    check(active("finn-growfs"), "filesystem growth service completed")
    expected = int(Path("/run/qa/expected-root-size").read_text())
    source = subprocess.check_output(["findmnt", "-n", "-o", "SOURCE", "/"], text=True).strip()
    header = subprocess.check_output(["dumpe2fs", "-h", source], text=True, stderr=subprocess.DEVNULL,
                                     env={**os.environ, "LC_ALL": "C"})
    fields = dict(line.split(":", 1) for line in header.splitlines() if ":" in line)
    check(int(fields["Block count"]) * int(fields["Block size"]) == expected,
          "ext4 expanded to the exact virtual disk boundary")
    guards = Path("/run/qa/expected-gpt")
    if guards.exists():
        root = Path(source).resolve()
        check(re.fullmatch("/dev/vd[a-z]5", str(root)), "root mounted from the fifth virtual partition")
        parent = root.with_name(root.name[:-1])
        block = Path("/sys/class/block") / parent.name
        check(int((block / "queue/logical_block_size").read_text()) == 4096, "4 KiB virtual sectors")
        partuuid = subprocess.check_output(["blkid", "-s", "PARTUUID", "-o", "value", str(root)],
                                           text=True).strip()
        check(partuuid and f"root=PARTUUID={partuuid}" in Path("/proc/cmdline").read_text().split(),
              "boot selected the intended partition UUID")
        esp_marker = Path("/run/qa/esp-size")
        esp_bytes = int(esp_marker.read_text()) if esp_marker.exists() else 0
        if esp_bytes:
            mounted = subprocess.check_output(["findmnt", "-n", "-o", "SOURCE", "/run/qa"],
                                              text=True).strip()
            check(mounted == str(parent) + "1" and esp_bytes == 512 << 20,
                  "EFI partition and root on the same virtual disk")
        with parent.open("rb", buffering=0) as disk:
            head = disk.read(1 << 20)
            if esp_bytes:
                boot = disk.read(4096)
                check(boot[82:90] == b"FAT32   " and int.from_bytes(boot[11:13], "little") == 4096,
                      "FAT32 ESP with 4 KiB sectors")
                disk.seek((1 << 20) + esp_bytes)
            head += disk.read(1 << 20)
            disk.seek((2 << 20) + esp_bytes + expected)
            tail = disk.read(2 << 20)
        check(hashlib.sha256(head + tail).hexdigest() == guards.read_text(),
              "both GPT headers and neighboring virtual partitions unchanged")
    vendor = Path("/usr/lib/firmware/vendor")
    payload = vendor / "apple/finn-qa.bin"
    expected_sha = Path("/run/qa/payload.sha")
    if expected_sha.exists():
        check(payload.stat().st_size == 64 << 20
              and hashlib.sha256(payload.read_bytes()).hexdigest() == expected_sha.read_text(),
              "64 MiB synthetic firmware preserved byte for byte")
    else:
        check(payload.read_bytes() == b"FinnOS QEMU firmware test", "synthetic firmware intact")
    check((vendor / ".vendorfw.manifest").is_file()
          and subprocess.check_output(["findmnt", "-n", "-o", "FSTYPE", "-T", str(vendor)],
                                      text=True).strip() == "tmpfs",
          "synthetic firmware passed through EFI and initramfs to RAM")
    if Path("/etc/systemd/system/finn-apple-keyring.service").exists():
        marker = Path("/var/lib/finn/initialize-keyring")
        def keyring_ready():
            if subprocess.run(["systemctl", "is-failed", "--quiet", "finn-apple-keyring"]).returncode == 0:
                raise RuntimeError("package keyring service failed, check GPGDir and the ARM trust roots")
            return not marker.exists()
        eventually(keyring_ready, "first-boot package keyring initialized", 150)
        keys = Path("/etc/pacman.d/gnupg/private-keys-v1.d")
        check(any(keys.glob("*.key")), "local package signing key exists")
        # The ARM package builder signs updates even when the base package
        # supplies only the desktop distribution's public keyring.
        vendor_repo = "omarchy" if Path("/boot/vmlinuz-linux-aurora").exists() else "asahi-alarm"
        expected_boot = ({"linux-aurora", "aura", "uboot-aurora"} if vendor_repo == "omarchy"
                         else {"linux-asahi", "m1n1", "uboot-asahi"})
        held = set(subprocess.check_output(["pacman-conf", "IgnorePkg"], text=True).split())
        modules = Path("/usr/lib/modules") / os.uname().release
        pkgbase = (modules / "pkgbase").read_text().strip()
        if not expected_boot.issubset(held) or pkgbase not in expected_boot:
            raise RuntimeError(f"Boot packages for {pkgbase} expected {sorted(expected_boot)}, got {sorted(held)}")
        log("boot packages held with matching running kernel modules")
        for repo in ("archlinuxarm", vendor_repo):
            trusted = Path(f"/usr/share/pacman/keyrings/{repo}-trusted")
            signers = [s.split(":", 1)[0] for s in trusted.read_text().splitlines()
                       if s and not s.startswith("#")]
            result = subprocess.run(["gpg", "--homedir", str(keys.parent), "--batch", "--with-colons",
                                     "--list-keys", *signers], capture_output=True, text=True, timeout=15)
            status = [line.split(":")[1] for line in result.stdout.splitlines() if line.startswith("pub:")]
            check(signers and result.returncode == 0 and len(status) == len(signers)
                  and all(v in {"f", "u"} for v in status), f"{repo} package signers trusted")
            if repo == vendor_repo:
                policy = subprocess.check_output(["pacman-conf", "-r", repo, "SigLevel"], text=True)
                check("PackageRequired" in policy and "TrustAll" not in policy,
                      f"{repo} requires trusted package signatures")
    # The separate Asahi kernel has built-in SEP support. A module directory
    # alone says nothing about whether the optional biometric path is active.
    check(not active("finn-apple-touch-id") and not Path("/dev/sep-bio").exists(),
          "Touch ID inactive")
    state = subprocess.getoutput("systemctl is-enabled finn-apple-touch-id.service")
    check(state == "disabled", "Touch ID service installed and disabled")
    if Path("/usr/local/libexec/finn-aurora-sep-load").exists():
        check(not Path("/sys/module/apple_sep").exists(), "Aurora SEP module not loaded")
        ready = "/usr/local/libexec/finn-touch-id-ready"
        check(subprocess.run([ready], check=False).returncode == 1
              and not Path("/run/finn-touch-id/attached").exists(), "reader preparation refuses a VM")
        check(subprocess.run(["systemd-analyze", "verify", "--man=no", "finn-apple-touch-id.service"],
                             capture_output=True).returncode == 0, "Touch ID unit dependencies")
        check("/dev/sep-bio rw" in subprocess.getoutput("systemctl show fprintd -p DeviceAllow --value"),
              "fprintd has SEP device policy")
        result = subprocess.run(["gdbus", "call", "--system", "--dest", "net.reactivated.Fprint",
                                 "--object-path", "/net/reactivated/Fprint/Manager",
                                 "--method", "net.reactivated.Fprint.Manager.GetDevices"],
                                capture_output=True, timeout=10)
        check(result.returncode == 0 and b"[]" in result.stdout, "fprintd sees no reader in QEMU")
        check(not active("finn-apple-touch-id") and not Path("/sys/module/apple_sep").exists(),
              "fingerprint discovery leaves SEP inactive")
    if "kunit.enable=1" in Path("/proc/cmdline").read_text().split():
        check_driver_aliases(Path("/usr/lib/modules") / os.uname().release,
                             json.loads(Path("/run/qa/drivers.json").read_text()))
        kernel_tests()
    for module in ("uleds", "uinput"):
        subprocess.run(["modprobe", module], check=True)

    # QEMU has no display backlight class device. Provide the DCP driver
    # attributes only inside this throwaway guest to test key routing.
    panel = Path("/run/qa-panel/apple-panel-bl")
    panel.mkdir(parents=True)
    (panel / "brightness").write_text("50")
    (panel / "max_brightness").write_text("100")
    subprocess.run(["mount", "--bind", str(panel.parent), "/sys/class/backlight"], check=True)

    # uleds exercises the real sysfs interface and udev video-group rule.
    with open("/dev/uleds", "r+b", buffering=0) as led:
        # The PWM LED on J713, J704 and J804 uses this exact bare name.
        name = "kbd_backlight"
        led.write(struct.pack("64si", name.encode(), 255))
        light = Path("/sys/class/leds") / name / "brightness"
        eventually(lambda: light.exists() and grp.getgrgid(light.stat().st_gid).gr_name == "video"
                   and light.stat().st_mode & 0o020, "keyboard light writable by video group")
        light.write_text("128")
        with open("/dev/uinput", "wb", buffering=0) as keyboard:
            for event in (0, 1, 17):  # EV_SYN, EV_KEY, EV_LED
                fcntl.ioctl(keyboard, 0x40045564, event)  # UI_SET_EVBIT
            for code in range(1, 249):
                fcntl.ioctl(keyboard, 0x40045565, code)  # UI_SET_KEYBIT
            fcntl.ioctl(keyboard, 0x40045569, 1)  # LED_CAPSL
            keyboard.write(struct.pack("80sHHHHI", b"Finn virtual keyboard", 3, 1, 1, 1, 0)
                           + bytes(64 * 4 * 4))
            fcntl.ioctl(keyboard, 0x5501)  # UI_DEV_CREATE
            time.sleep(2)
            caps = list(Path("/sys/class/leds").glob("input*::capslock/brightness"))
            check(caps and all(p.read_text().strip() == "0" for p in caps), "Caps Lock off")
            click(keyboard.fileno(), 58)
            eventually(lambda: all(p.read_text().strip() == "1" for p in caps), "Caps Lock on")
            # Attach a second keyboard while locked, then toggle the first.
            # This catches stale LEDs when no new Wayland modifier event fires.
            with open("/dev/uinput", "wb", buffering=0) as extra:
                for event in (0, 1, 17):  # EV_SYN, EV_KEY, EV_LED
                    fcntl.ioctl(extra, 0x40045564, event)
                for code in range(1, 100):
                    fcntl.ioctl(extra, 0x40045565, code)
                fcntl.ioctl(extra, 0x40045569, 1)  # LED_CAPSL
                extra.write(struct.pack("80sHHHHI", b"Hotplug keyboard", 3, 2, 2, 1, 0) + bytes(1024))
                fcntl.ioctl(extra, 0x5501)
                def leds():
                    return [p.read_text().strip() for p in Path("/sys/class/leds").glob("input*::capslock/brightness")]
                eventually(lambda: leds() == ["1"] * (len(caps) + 1), "new keyboard follows Caps Lock")
                click(keyboard.fileno(), 58)
                eventually(lambda: leds() == ["0"] * (len(caps) + 1), "Caps Lock off on both keyboards")
                fcntl.ioctl(extra, 0x5502)
            for code, level in ((230, 153), (229, 128), (228, 0), (228, 128), (225, 153), (224, 128)):
                if code in (224, 225):
                    press(keyboard.fileno(), 42, 1)  # Shift + monitor brightness
                click(keyboard.fileno(), code)
                if code in (224, 225):
                    press(keyboard.fileno(), 42, 0)
                eventually(lambda: int(light.read_text()) == level, f"key {code} brightness {level}")
            check((panel / "brightness").read_text() == "50", "keyboard light leaves display unchanged")
            for code, level in ((225, "55"), (224, "50")):
                click(keyboard.fileno(), code)
                eventually(lambda: (panel / "brightness").read_text() == level, f"panel fixture brightness {level}")
            check(int(light.read_text()) == 128, "display keys leave keyboard light unchanged")
            if Path("/run/qa/session.py").is_file():
                from session import session_tests
                session_tests(keyboard.fileno(), press, click, eventually, check)
            fcntl.ioctl(keyboard, 0x5502)  # UI_DEV_DESTROY
    subprocess.run(["umount", "/sys/class/backlight"], check=True)
    log("PASS")


if __name__ == "__main__":
    try:
        run()
    except Exception as exc:
        log(f"FAIL {exc}")
        raise
