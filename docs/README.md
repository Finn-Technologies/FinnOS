# FinnOS Documentation

Every document in this directory is the single source of truth for its topic. Start with [AGENTS.md](../AGENTS.md) if you are an AI coding agent, or [README.md](../README.md) for a top-level project overview.
[Explore the searchable system map](system-map.html) · [View the architecture diagram](system-map.svg)

Open the HTML file locally from a checkout. Rebuild its index with `python3 scripts/system-map.py`.


| Document | Covers |
| :--- | :--- |
| [mcp-and-vm.md](mcp-and-vm.md) | **`finn-mcp` MCP server**, SSH-to-VM agent workflow, VM discovery/provisioning, native FinnOS verification |
| [architecture.md](architecture.md) | Boot chain, `finn-comp` (`SceneLayer`), `finn-session` protocol, `finn-shell`, login/accounts/security, shared paths, and **what is not here yet** |
| [apps-and-sdk.md](apps-and-sdk.md) | 12 registry apps + 4 system apps, `FinnUI 1.0` controls, `ui/_tokens.fui` design tokens, `finn-sdk` CLI |
| [deepsystem.md](deepsystem.md) | DeepSystem and CoreAI: local models, API providers, no shipped weights, nothing starts at login |
| [editor-math.md](editor-math.md) | Notes data safety (atomic saves, no-clobber renames) and Calculator math semantics |
| [compatibility.md](compatibility.md) | Linux, Windows (`finn-win`), macOS (`finn-darwin`), OpenHarmony (`finn-ohos`), and Android (`finn-android`) runtimes |
| [hardware.md](hardware.md) | Supported architectures, verified VMs, storage floors, Apple Wi-Fi licensing, and unverified hardware |
| [apple-silicon.md](apple-silicon.md) | Apple Silicon M1–M6 AArch64 image, 16 KiB pages, Aurora Silicon and Asahi Linux building blocks |
| [macbook-support.md](macbook-support.md) | Pre-Apple Silicon Intel MacBook profiles, Force Touch quirks and the `finn-macbook-setup` helper |
| [apple-t2.md](apple-t2.md) | Experimental x86_64 T2 image (`MacBookAir9,1`), t2linux kernel and built-in keyboard/trackpad |
| [networking.md](networking.md) | NetworkManager, Wi-Fi (`finn-wifi-join`), saved networks, proxy (`finn-proxy`), VPN (`finn-vpn`), drivers |
| [apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md) | Opt-in proprietary Broadcom `broadcom-wl` and `b43` firmware installation & removal |
| [secure-boot.md](secure-boot.md) | Owner-signed USB image (`base/mkfinnsecure`) for a single x86_64 UEFI machine |
| [shell-polish.md](shell-polish.md) | Search and quick-settings behaviour: keyboard navigation, matching, blur tracking across popovers |
| [ota.md](ota.md) | Ed25519 A/B OTA updater (`finn-update`), zstd deltas, boot backends, publishing, loopback verification |
| [repo.md](repo.md) | First-party `[finnos]` pacman repository, signing keys, `finnos-keyring`, and `SigLevel = Required` |
| [repositories.md](repositories.md) | Monorepo and the 16 Finn-Technologies repositories, standalone export and `components.lock` pins |
| [testing.md](testing.md) | Host Python suite, C++20 ASan/UBSan unit tests, linting, benchmarks, live VM checks, and verification gaps |

### Subsystem READMEs
- [base/README.md](../base/README.md) — Base system, systemd units, `setup.sh`, and `mkfinniso` ISO builder
- [vm/README.md](../vm/README.md) — Hypervisor setup (Lima/QEMU, VMware Workstation/Fusion), `deploy.sh`, `shot.sh`, offline installer
- [repo/README.md](../repo/README.md) — Pacman repo signing and publishing scripts
- [NAMING.md](../NAMING.md) — Product, app, binary, library, and visual brand rules
- [CONTRIBUTING.md](../CONTRIBUTING.md) — Human contributor workflow
