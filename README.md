# FinnOS

FinnOS is a desktop Linux operating system built around a custom Qt 6 Wayland compositor (`finn-comp`), an adaptive Qt Quick shell (`finn-shell`), a minimal UNIX-socket session broker (`finn-session`), the `FinnUI` / `FinnSDK` toolkit, Ed25519-signed A/B OTA updates (`finn-update`), and clean-room multi-platform app compatibility layers.

- **Current version:** `0.0.3` (see `VERSION`)
- **Architectures:** `x86_64` and `aarch64`
- **License:** MIT (FinnOS code; see [LICENSE](LICENSE), [NOTICE](NOTICE), and [CREDITS](CREDITS))

---

[Set up Android apps with apklayer](docs/compatibility.md#5-android-apps-with-apklayer) · trusted APKs only.

## Core Architecture at a Glance

[Component repositories](docs/repositories.md) · [Rust preview and VM screenshots](rust/README.md) · [FinnOS SDK](https://github.com/Finn-Technologies/FinnOS-SDK)

[Architecture diagram](docs/system-map.svg) · [Searchable source index](docs/system-map.html) (open locally)


```
UEFI / BIOS (finn-boot / GRUB)
  └─ Plymouth boot splash (72×72 Finn mark on #0B0E14)
       └─ finn-comp (root:finn, Qt 6 Wayland/EGLFS compositor, /run/finn/wayland-0)
            ├─ finn-greeter + finn-login-auth (/run/finn/login.sock, PAM)
            └─ Signed-in user session:
                 ├─ finn-session ($XDG_RUNTIME_DIR/finn/session.sock, SO_PEERCRED)
                 ├─ finn-shell (Qt Quick adaptive System UI overlay)
                 ├─ finn-wallpaper (LayerBackground surface)
                 ├─ finn-mcp (stdio MCP server for local & SSH AI agents)
                 └─ Apps (12 registry + Linux / Windows / macOS / OHOS / Android)
```

---

## First-Party Applications

Twelve registry applications ship in `assets/apps.registry`:
`Settings`, `Files`, `Terminal`, `DeepSystem`, `Notes`, `Store`, `Viewer`, `Monitor`, `Calculator`, `Archive`, `Capture`, and `Flourish` (Chromium/QtWebEngine browser).

Press **Ctrl+P** in Viewer, Files, Notes or Flourish to [preview, print or save a PDF](docs/apps-and-sdk.md#printing).
In Files, right-click a document, choose **Print…** and select a nearby printer.

Four non-registry system applications support the OS lifecycle:
`finn-greeter` (login), `finn-oobe` (first-boot setup), `recovery-mode` (offline installer and disk utility), and `finn-wallpaper`.

---

## Quick Start

### Develop from macOS, Windows, or Linux (VM Workflow)
FinnOS is built and verified inside a Linux VM (or on native FinnOS hardware). AI agents and developers interact with the live desktop over SSH using **`finn-mcp`**.

- **Apple Silicon macOS (Lima + QEMU/HVF):**
  ```sh
  brew install lima qemu
  vm/dev.sh
  ```
- **x86_64 VMware Workstation / Fusion:**
  ```sh
  vm/create-dev-vm.sh FinnOS-dev finnos.iso
  ```
- **Deploy to an existing non-Lima VM:**
  ```sh
  FINN_HOST=finn@10.211.55.6 vm/deploy.sh
  ```

See [docs/mcp-and-vm.md](docs/mcp-and-vm.md) for MCP-over-SSH setup and [vm/README.md](vm/README.md) for hypervisor details.

### Build Natively on FinnOS / Pacman-Based Linux
```sh
make                 # Build compositor, session, Qt6 plugins, FinnUI, shell, apps, tools
make boot            # Build UEFI bootloader (finn-bootx64.efi, finn-bootaa64.efi)
make lint            # Style, token sync, zero app IDs in src/comp, branding check
make test            # Host Python test suite
make test-unit       # C++20 ASan/UBSan unit tests
sudo make install    # Install runtime, assets, systemd units, and tools
```

### Building the Medium (Bootable ISO)
On a pacman-based Linux host:
```sh
sudo base/mkfinniso finnos.iso
```
Verify unit parity and image wiring without building an ISO:
```sh
base/mkfinniso --check
```
See [base/README.md](base/README.md) for `x86_64` and `aarch64` ISO build modes.

---

## Apple Silicon Support

FinnOS Apple Silicon (M1–M6 and MacBook Neo) hardware support is built on **[Aurora Silicon](https://aurorasilicon.org)** ([`github.com/aurora-silicon`](https://github.com/aurora-silicon))—including `linux-aurora`, `aura`, `uboot-aurora`, `aurora-audio`, `speakerguardd`, `aurora-sep` (opt-in Touch ID), and `mesa-aurora` / `vulkan-aurora`—alongside foundational upstream work from **[Asahi Linux](https://asahilinux.org)**. See [docs/apple-silicon.md](docs/apple-silicon.md) for board coverage, speaker protection, Touch ID safety notes, and installation details.

---

## Documentation

Start at [docs/README.md](docs/README.md) for the full documentation index, or [AGENTS.md](AGENTS.md) if you are an AI agent.
