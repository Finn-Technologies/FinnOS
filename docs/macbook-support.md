# Intel MacBook & Touch Bar Support (Pre-Apple Silicon)

FinnOS includes hardware profiles, udev rules, libinput Force Touch / SPI trackpad quirks, ACPI sleep wakeup mitigation, and the `finn-macbook-setup` helper for **pre-Apple Silicon Intel MacBooks (2008–2020)**. For **Apple Silicon Macs (M1–M6 and MacBook Neo)**, see [apple-silicon.md](apple-silicon.md).

> **Verification status:** Hardware classification (`src/system/macbook_profile.hpp`), `tools/finn-macbook-setup`, udev rules, libinput quirks, and systemd unit wiring are unit-tested on host. Live bare-metal validation on physical Intel MacBook hardware is **not yet verified**.

---

## 1. Supported Intel MacBook Generations

| Models | Years | Touch Bar | Keyboard / Trackpad | Audio Stack | Wi-Fi Tier | Recommended Scale |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `MacBookPro15,1`–`15,4`, `16,1`–`16,4` | 2018–2020 | **Yes (T2)** (`tiny-dfr`) | `t2bce_vhci` | `t2bce_audio` | `brcmfmac-t2` | `2.0x` Retina |
| `MacBookAir8,1`–`8,2`, `9,1` | 2018–2020 | No | `t2bce_vhci` | `t2bce_audio` | `brcmfmac-t2` | `2.0x` Retina |
| `MacBookPro13,2`, `13,3`, `14,2`, `14,3` | 2016–2017 | **Yes (T1 iBridge)** (`tiny-dfr`) | `bcm5974` + `hid_apple` | `snd_hda_cs8409` | `brcmfmac` | `2.0x` Retina |
| `MacBookPro13,1`, `14,1` | 2016–2017 | No | `applespi` + `spi_pxa2xx_platform` + `intel_lpss_pci` | `snd_hda_cs8409` | `brcmfmac` | `2.0x` Retina |
| `MacBook8,1`, `9,1`, `10,1` (12" Retina) | 2015–2017 | No | `applespi` + `spi_pxa2xx_platform` + `intel_lpss_pci` | `snd_hda_intel` | `brcmfmac` | `2.0x` Retina |
| `MacBookPro10,1`–`12,1` | 2012–2015 | No | `bcm5974` + `hid_apple` | `snd_hda_intel` | `broadcom-wl` / `brcmfmac` (`12,x`) | `2.0x` Retina |
| `MacBookAir6,1`–`7,2` | 2013–2017 | No | `bcm5974` + `hid_apple` | `snd_hda_intel` | `broadcom-wl` | `1.0x` |
| `MacBookPro1,1`–`9,2`, `MacBookAir1,1`–`5,2`, `MacBook1,1`–`7,1` | 2006–2012 | No | `bcm5974` + `hid_apple` | `snd_hda_intel` | `b43` / `broadcom-wl` | `1.0x` |

---

## 2. Intel T2 MacBooks

For the **2020 Intel MacBook Air** (`MacBookAir9,1`), start with the experimental
[x86_64 T2 image](apple-t2.md). The generic installer lacks the internal USB
controller driver. The setup helper can identify the machine on either image.
The M1 Air (`MacBookAir10,1`) uses the [Apple Silicon path](apple-silicon.md).

## 3. Quick Setup (`finn-macbook-setup`)

Inspect your detected model and required driver stack:

```sh
finn-macbook-setup detect
finn-macbook-setup status
```

Apply the module and backlight settings. The helper writes `mbpfan.conf` only on pre-T2 models and `tiny-dfr/config.toml` only on models with a Touch Bar.

```sh
sudo finn-macbook-setup apply
```

Preview without writing files:

```sh
finn-macbook-setup apply --dry-run
```

Revert all generated overrides cleanly:

```sh
sudo finn-macbook-setup revert
```

---

## 4. Touch Bar, Audio, Wi-Fi & Power Notes

- **Touch Bar (2016–2017 T1 & 2018–2020 T2):** `finn-macbook-setup apply` writes `/etc/tiny-dfr/config.toml` with Escape, Display Brightness, Media, Volume, pixel-shift burn-in protection, adaptive brightness, and `Fixel Display` typography. On T1 models (`MacBookPro13,2`/`13,3`/`14,2`/`14,3`), install the `apple-ibridge` / `apple-ib-tb` kernel modules and `tiny-dfr`; on T2 models (`15,x`/`16,x`), use a T2-enabled kernel (`t2bce_vhci`, `hid-appletb-bl`, `hid-appletb-kbd`) plus `tiny-dfr`.
- **2016–2017 MacBook Pro Audio (Cirrus Logic CS8409):** If built-in speakers are silent on `MacBookPro13,x` / `14,x`, install the out-of-tree `snd-hda-macbookpro` DKMS codec driver.
- **Broadcom Wi-Fi:** Models using `broadcom-wl` (2012–2015) or `b43` (2006–2012) use FinnOS's opt-in `finn-apple-wifi` helper (`docs/apple-wifi-broadcom-wl.md`). For T2 models, use [the local firmware importer](apple-t2.md#wi-fi-and-bluetooth).
- **Lid-Close Sleep Stability:** `finn-macbook-quirks.service` runs `finn-macbook-setup apply-runtime` at boot on Apple hardware only, disabling spurious `XHC1` and `ARPT` ACPI wakeup triggers in `/proc/acpi/wakeup` on those models. Sleep and wake still require a hardware test.
- **Force Touch & SPI Trackpads:** `/etc/libinput/local-overrides.quirks` ships calibrated palm and thumb pressure thresholds for Apple SPI and USB Force Touch trackpads.
