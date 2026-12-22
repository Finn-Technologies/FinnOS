# Naming & Brand Rules

FinnOS maintains strict, consistent naming across user interfaces, binaries, libraries, packages, and documentation.

---

## 1. Platform & Product Names

Platform names are single CamelCase words without spaces:

| Name | Meaning |
| :--- | :--- |
| **FinnOS** | The operating system |
| **FinnUX** | The user experience and visual design system |
| **FinnUI** | The UI toolkit (`libfinnui`, `libfinnui_qml`, QML module `FinnUI 1.0`) |
| **FinnSDK** | The app development kit (`finn-sdk`, CMake `FinnSDK::*`, `finnsdk.pc`) |
| **FinnAI** | Reserved brand for future opt-in AI features (off by default, not implemented) |

**Forbidden names** (never use in UI, docs, or code): `Findex`, `Finka`, `Finnix`, `FinnX`, `Finn Shell` (as a user-facing product name).

---

## 2. First-Party Applications

First-party apps use **standalone names** (usually plain nouns) in user-facing UI and documentation — **never** prefix them with `Finn` (write `Settings`, `Files`, `Store`, not `Finn Settings` or `Finn Files`):

`Settings`, `Files`, `Terminal`, `DeepSystem`, `Notes`, `Store`, `Viewer`, `Monitor`, `Calculator`, `Archive`, `Capture`, `Flourish`.

Their corresponding app IDs in `assets/apps.registry` are lowercase single words (`settings`, `files`, `terminal`, `deepsystem`, `notes`, `store`, `viewer`, `monitor`, `calculator`, `archive`, `capture`, `flourish`).

---

## 3. Binaries, Libraries & Packages

- **Binaries:** lowercase, hyphen-separated with `finn-` prefix (e.g., `finn-comp`, `finn-session`, `finn-shell`, `finn-mcp`, `finn-update`, `finn-sdk`, `finn-darwin`, `finn-ohos`, `finn-apklayer-setup`, `finn-greeter`, `finn-oobe`, `finn-settings`). Exception: `recovery-mode`.
- **Libraries:** `libfinnui`, `libfinnui_qml`, `libfinnplatformtheme.so`, `libfinnstyle.so`, `libfinn_wl_clamp.so`.
- **Systemd units:** `finn-<role>.service` / `.timer` (e.g., `finn-comp.service`, `finn-update-check.timer`).
- **Repository & branding:** `https://github.com/Finn-Technologies/FinnOS` (`ID=finnos`, `PRETTY_NAME="FinnOS"`). Never leak upstream distribution names into user-visible strings or docs (`tools/check-branding.sh` enforces this).

---

## 4. Visual Identity

- **Mark:** 2×2 dots plus sparkle in `#7AB8FF` on `#0B0E14`.
- **Boot splash:** 72×72 white mark on `#0B0E14` (`finn::kBootMarkSizePx = 72` in `src/common/paths.hpp`), matching the OOBE intro logo with zero size jump.
- **Wordmark:** `FinnOS` set in **Fixel Display SemiBold** — never all-caps, never letterspaced, never split with a space.
- **Ribbon ("hi."):** belongs exclusively to the OOBE first-boot flow.
