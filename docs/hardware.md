# Hardware Support & Verification Matrix

FinnOS targets 64-bit **`x86_64`** and **`aarch64`** systems. 32-bit architectures (`i686`, `armv7h`) are unsupported.

Trackpad scrolling follows finger movement by default. Turn off **Natural scrolling** in Settings to reverse it. Existing `natural_scroll=0` preferences remain off. Physical mouse wheels keep their usual direction. In UTM, QEMU USB tablet and mouse devices carry both host trackpad and wheel input, so the toggle affects both.

---

## 1. Reference & Verified Targets

| Target | Architecture | Status | Notes |
| :--- | :--- | :--- | :--- |
| **QEMU / KVM + Lima (`aarch64 development VM`)** | `aarch64` | **Verified** | Primary Apple Silicon dev VM (`vm/dev.sh`, `virtio-gpu` DRM / `eglfs_kms`) |
| **VMware Workstation / Fusion** | `x86_64`, `aarch64` | **Verified** | `vm/create-dev-vm.sh` (BIOS on `x86_64`, SVGA3D/pixman); ARM64 ISO uses a 16 MiB FAT16 El Torito helper (32,768 sectors) to avoid Fusion 26.0.1 "No Media" on oversized EFI images |
| **UTM / QEMU** | `aarch64`, `x86_64` | **Verified** | Boots ISO and installed disks (`vm/test-boot.sh` tests `x86_64` boot) |
| **VirtualBox** | `x86_64` | **Verified** | Supported via `finn-guest-tools` |
| **Bare-metal Intel / AMD / NVIDIA GPUs** | `x86_64` | **Not verified** | DRM/KMS hot-reload and discrete GPU paths are untested on physical hardware |
| **Touchscreens, styluses & S0ix/S3 suspend-resume** | `x86_64`, `aarch64` | **Not verified** | No physical touch or deep-sleep validation yet |
| **Physical eMMC / SD / USB flash boot** | `x86_64`, `aarch64` | **Not verified** | Storage planner supports it, but hardware boot is untested |
| **Real-disk A/B power-loss rollback** | `x86_64`, `aarch64` | **Not verified** | Verified on loopback ext4 (`ota/verify-ab-linux.sh`), not physical power-cut |
| **Physical Apple iMac Broadcom Wi-Fi** | `x86_64` | **Not verified** | Helper and Settings UI are unit-tested; live association on physical iMac hardware is unverified |
| **Intel MacBooks before T2 (2008–2017)** | `x86_64` | **Not verified** | Host tests cover [MacBook profiles](macbook-support.md), `finn-macbook-setup`, Touch Bar configuration, libinput quirks and the ACPI sleep service. |
| **Intel T2 MacBooks (2018–2020)** | `x86_64` | **Experimental** | [T2 image](apple-t2.md) with early keyboard and trackpad modules, PipeWire profiles and local radio firmware import. Physical verification is pending. |
| **Apple Silicon Macs (M1–M6 and MacBook Neo)** | `aarch64` (16 KiB pages) | **Experimental** | Built on **[Aurora Silicon](https://aurorasilicon.org)** ([`github.com/aurora-silicon`](https://github.com/aurora-silicon)) and **[Asahi Linux](https://asahilinux.org)** (`linux-aurora`, `aura`, `uboot-aurora`, `speakerguardd`, `aurora-audio`, `aurora-sep`). 65 board profiles, matched boot bundles, and ARM64 VM tests. On physical J713 (M4 MacBook Air 13"), display, keyboard, trackpad, keyboard backlight, Caps Lock LED, and Wi-Fi have been verified; internal speakers require Aurora Silicon's `speakerguardd` with the host's macOS speaker tuning bundle, AOP microphone capture is unverified on FinnOS, and Touch ID (`finn-apple-touch-id.service`) is opt-in per `XART-SAFETY.md`. J833ct installation is blocked by the missing internal NVMe node. See [Apple Silicon](apple-silicon.md). |

---

### Pointer input in Recovery

Both `finn.install` (standard and owner-signed USB) and `finn.recovery` use Qt
directly. Touchpads, mice and pointing sticks keep their default seat there.
On the installed desktop, `finn-comp` opens those devices by path while
`seat99` keeps Qt from processing them a second time. Touchscreens and tablets
stay with Qt. When installing rules over an older build, `make install-udev-rules`
disables the unmodified legacy `99-finn-touchpad.rules`. Check local edits to
that rule separately if a touchpad still shows `ID_SEAT=seat99` in Recovery.

In a Linux development VM, run
`python3 tests/verify_pointer_seats.py /sys/class/input/eventN` with an existing
input event and a recent `udevadm`. This tests the rules with synthetic device
classifications and boot flags. Also test motion and clicking on the live image.

### Typing in Recovery

From the hub, press **Ctrl+Alt+K**, enter `tr`, then press **Return**. Check
for **Active layout · Turkish Q (Türkçe)**. Press **Esc** to return to the hub.
**Ctrl+Alt+T** opens or hides Terminal, even when Terminal has focus. On
Turkish Q, use **Shift+7** for `/` and **AltGr+<** for `|` on the ISO key
next to left Shift. The search field can also be used to check typing.
To return to US English, clear the search field and enter `us`.

The choice applies immediately to Recovery and the installer. A fresh install
seeds the system keyboard settings from an explicit selection and sets the
Turkish console keymap to `trq` for `tr`. The CLI equivalent is
`finn-install --keyboard tr` with the usual disk and install options.
Confirm the layout again in first setup, where region selection can change it.
Repair and reinstall leave existing keyboard settings alone.

## 2. Storage Requirements (`src/recovery`)

- **Standard desktop install:** `12 GiB` minimum disk (`512 MiB` EFI System Partition).
- **A/B OTA rollback layout (`FINNOS_A` + `FINNOS_B` + `FINNOS_DATA`):** `14 GiB` minimum disk (`1024 MiB` EFI System Partition).
- **Compact flash (`< 64 GiB` eMMC / SD / USB):** `8 GB` minimum single-system install (`256 MiB` EFI System Partition).
- `finn-growfs.service` automatically expands the final ext4 partition when more than `64 MiB` of trailing free space is present.

---

## 3. Apple iMac Broadcom Wi-Fi Licensing Boundary

Older Intel iMacs (2006–2015) use Broadcom PCIe Wi-Fi adapters (`14e4:*`) with three distinct driver and license tiers:

1. **In-kernel `brcmfmac` (BCM43602 `14e4:43ba`, BCM4364 `14e4:4464`):** Handled by the kernel driver; no opt-in installer required.
2. **In-kernel `b43` / `brcmsmac` (`GPL-2.0` kernel drivers):** `x86_64` images ship `linux-firmware-broadcom` (redistributable `brcmsmac` firmware under Broadcom's license, not MIT) and `b43-fwcutter`. The `b43` firmware itself is **proprietary** and is **not** shipped in the image; users can opt in via Settings → Network → Apple Wi-Fi or `sudo finn-apple-wifi install-b43 --accept-license`.
3. **BCM4360 (`14e4:43a0`, late-2013–2015 iMacs):** Requires Broadcom's **proprietary** `broadcom-wl` driver (`broadcom-wl-dkms`), which FinnOS does not ship. See [apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md) for opt-in installation and removal.

FinnOS's own code and helper scripts remain **MIT**-licensed throughout.
