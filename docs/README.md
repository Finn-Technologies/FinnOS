# FinnOS Documentation

Every document in this directory is the single source of truth for its topic. Start with [AGENTS.md](../AGENTS.md) if you are an AI coding agent, or [README.md](../README.md) for a top-level project overview.
[Explore the searchable system map](system-map.html) · [View the architecture diagram](system-map.svg)

Open the HTML file locally from a checkout. Rebuild its index with `python3 scripts/system-map.py`.


| Document | Covers |
| :--- | :--- |
| [mcp-and-vm.md](mcp-and-vm.md) | **`finn-mcp` MCP server**, SSH-to-VM agent workflow, VM discovery/provisioning, native FinnOS verification |
| [architecture.md](architecture.md) | Boot chain, `finn-comp` (`SceneLayer`), `finn-session` protocol, `finn-shell`, login/accounts/security, shared paths, and **what is not here yet** |
| [apps-and-sdk.md](apps-and-sdk.md) | 12 registry apps + 4 system apps, `FinnUI 1.0` controls, `ui/_tokens.fui` design tokens, `finn-sdk` CLI |
| [compatibility.md](compatibility.md) | Linux, Windows (`finn-win`), macOS (`finn-darwin`), OpenHarmony (`finn-ohos`), and Android (`finn-android`) runtimes |
| [hardware.md](hardware.md) | Supported architectures, verified VMs, storage floors, Apple Wi-Fi licensing, and unverified hardware |
| [networking.md](networking.md) | NetworkManager, Wi-Fi (`finn-wifi-join`), saved networks, proxy (`finn-proxy`), VPN (`finn-vpn`), drivers |
| [apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md) | Opt-in proprietary Broadcom `broadcom-wl` and `b43` firmware installation & removal |
| [ota.md](ota.md) | Ed25519 A/B OTA updater (`finn-update`), zstd deltas, boot backends, publishing, loopback verification |
| [repo.md](repo.md) | First-party `[finnos]` pacman repository, signing keys, `finnos-keyring`, and `SigLevel = Required` |
| [testing.md](testing.md) | Host Python suite, C++20 ASan/UBSan unit tests, linting, benchmarks, live VM checks, and verification gaps |

### Subsystem READMEs
- [base/README.md](../base/README.md) — Base system, systemd units, `setup.sh`, and `mkfinniso` ISO builder
- [vm/README.md](../vm/README.md) — Hypervisor setup (Lima/QEMU, VMware Workstation/Fusion), `deploy.sh`, `shot.sh`, offline installer
- [repo/README.md](../repo/README.md) — Pacman repo signing and publishing scripts
- [NAMING.md](../NAMING.md) — Product, app, binary, library, and visual brand rules
- [CONTRIBUTING.md](../CONTRIBUTING.md) — Human contributor workflow
