# Independent review — `assets/app-alternatives.tsv`

**Date:** 2026-12-10
**Rows checked:** 30 (spread over all five classes and all research areas R1–R10 + Rgap)
**Reviewer:** R11 (independent cross-check)

## Method

- **Flathub targets** (`native`, `alternative`): `curl -s -o /dev/null -w '%{http_code}' https://flathub.org/api/v2/appstream/<id>`, expecting 200. All 16 IDs were queried live; `research/flathub-check.json` was *not* trusted (it is a pre-existing artifact and only says 131/131 OK).
- **Pattern**: the documented installer filename was taken from the row's `beleg` (GitHub release asset list / winget manifest `InstallerUrl` / vendor download) and tested with Python `re.fullmatch(pattern, filename, re.I)`. Every pattern was also tested against `setup.exe` and `install.exe`; none matches.
- **Source URL**: `curl -L` and HTTP status recorded. A 403 that only appears for a browser User-Agent was re-tested with a plain client; a 403 that persists is reported as bot-gated, not dead.
- **`finn` targets**: checked against `assets/apps.registry` IDs.
- **`web` targets**: `https://` prefix + live request.
- **`skip` rows**: note read against the class definition in `docs/app-alternatives.md` ("not needed on Linux").

`#` below is the line number in `assets/app-alternatives.tsv` (so a finding can be fixed in place).

## Results

| # | windows_name | class | target | Flathub / URL status | pattern example (documented) | pass/fail | finding |
|---|---|---|---|---|---|---|---|
| 2 | Google Chrome | native | com.google.Chrome | Flatpak 200 / src 200 | `ChromeSetup.exe` | PASS | Clean. |
| 9 | Microsoft Teams | alternative | com.github.IsmaelMartinez.teams_for_linux | Flatpak 200 / src 200 | `MSTeams-x64.msix` | PASS | Clean. |
| 14 | WhatsApp | web | https://web.whatsapp.com | 200 / src 200 | `WhatsAppSetup.exe` | PASS | Clean. |
| 23 | Anki | native | net.ankiweb.Anki | Flatpak 200 / src 200 | `anki-26.11-win-x64.msi` | PASS | Clean. |
| 32 | MiKTeX | skip | — | src 200 | `basic-miktex-25.12-x64.exe` | **FAIL** | Note says "MiKTeX gibt es nur fuer Windows und macOS". Its own source (`miktex.org/download`) documents Linux packages incl. Fedora. False premise. |
| 37 | Jupyter Notebook | web | https://jupyter.org/try | 200 / src 200 | `JupyterLab-Setup-Windows-x64.exe` | PASS* | Web target is valid, but `org.jupyter.JupyterLab` is on Flathub (200); note implies there is no Linux client. |
| 44 | KiCad | native | org.kicad.KiCad | Flatpak 200 / src 200 | `kicad-10.0.8-x86_64.exe` | PASS | Clean. |
| 54 | MPC-HC | alternative | io.mpv.Mpv | Flatpak 200 / src 200 | `MPC-HC.2.8.6.x64.exe` | PASS* | Note claims MPC-HC "wird nicht mehr aktiv entwickelt"; the row's own beleg is the actively maintained clsid2 fork (2.8.6). Replacement is still sound. |
| 55 | Spotify | native | com.spotify.Client | Flatpak 200 / src 200 | `SpotifySetup.exe` | PASS | Clean. |
| 73 | FL Studio | alternative | io.lmms.LMMS | Flatpak 200 / src 200 | `flstudio_win64_26.2.1.5875.exe` | PASS | Clean. Filename confirmed via the vendor redirect. |
| 77 | MusicBrainz Picard | native | org.musicbrainz.Picard | Flatpak 200 / src 200 | `MusicBrainz-Picard-3.0.6.exe` | PASS | Clean; pattern also matches the `picard-setup-*` variant. |
| 80 | Paint.NET | alternative | com.github.PintaProject.Pinta | Flatpak 200 / src 200 | `paint.net.5.2.1.winmsi.x64.zip` | PASS | Clean. |
| 84 | DaVinci Resolve | web | https://www.blackmagicdesign.com/products/davinciresolve | 200 / src 200 | `DaVinci_Resolve_21.2.1_Windows.zip` | **FAIL** | `web` means "official web version" (`docs/app-alternatives.md`). Resolve has no web version; the target is a marketing page and the note itself describes a native Linux build. The sheet would show "Open website" for an app that must be downloaded. |
| 92 | IrfanView | finn | viewer | registry OK / src 200 | `iview476_x64_setup.exe` | PASS | Clean. |
| 95 | FastStone Image Viewer | finn | viewer | registry OK / src 200 | `FSViewerSetup83.exe` | PASS | Clean. |
| 96 | Greenshot | finn | capture | registry OK / src 200 | `Greenshot-INSTALLER-1.3.328-RELEASE.exe` | PASS | Clean. |
| 101 | AutoCAD | alternative | org.freecad.FreeCAD | Flatpak 200 / **src 403** | `ACD_2027_english_us_win_db_002_002.7z` | PASS* | Autodesk returns 403 to non-browser clients (gated, not dead). The beleg is a Chocolatey page that does not document the `.7z` filename; the example exists only in the note. |
| 120 | Steam | native | com.valvesoftware.Steam | Flatpak 200 / src 200 | `SteamSetup.exe` | PASS | Clean. |
| 127 | Roblox | alternative | org.vinegarhq.Sober | Flatpak 200 / src 200 | `RobloxPlayerInstaller.exe` | PASS | Clean. |
| 128 | Roblox Studio | alternative | org.vinegarhq.Vinegar | Flatpak 200 / src 200 | `RobloxStudioInstaller.exe` | PASS* | Note says Vinegar uses the "Sober-Stack"; Vinegar is a separate Wine-based bootstrapper (Flathub summary: "bootstrapper for running Roblox Studio on Linux"). |
| 132 | Git | skip | — | src 200 | `Git-2.56.1.2-64-bit.exe` | PASS | Clean; note explains base-system git. |
| 138 | IntelliJ IDEA | native | com.jetbrains.IntelliJ-IDEA-Community | Flatpak 200 / src 200 | `idea-2025.3.exe` | PASS* | The pattern also matches the *Ultimate* installer (`idea-2025.3.exe`), while the target is Community. Note explains the Ultimate Flatpak, so acceptable, but edition is not distinguished. |
| 170 | Microsoft OneDrive | web | https://onedrive.com | 200 (403 to some clients) / src 200 | `OneDriveSetup.exe` | PASS* | `onedrive.com` is a landing/redirect host; the actual web app is `https://onedrive.live.com`. |
| 179 | WireGuard | skip | — | src 200 | `wireguard-installer.exe` | PASS | Clean; kernel/NetworkManager rationale is correct. |
| 200 | Driver Booster | skip | — | src 200 | `driver_booster_setup.exe` | PASS | Clean. |
| 213 | Logitech Unifying Software | alternative | io.github.pwr_solaar.solaar | Flatpak 200 / src 200 | `unifying252.exe` | PASS | Clean. |
| 222 | Everything | alternative | io.github.cboxdoerfer.FSearch | Flatpak 200 / src 200 | `Everything-1.4.1.1031.x64-Setup.exe` | PASS | Clean. |
| 229 | Power BI Desktop | web | https://app.powerbi.com | 200 / src 200 | `PBIDesktopSetup-2026-01_x64.exe` | PASS | Clean (web service is the official Linux-accessible counterpart). |
| 237 | ChatGPT | web | https://chatgpt.com | 200 / src 200 | `ChatGPT-Installer.exe` | PASS | Clean. |
| 251 | Adobe Acrobat Reader | finn | viewer | registry OK / src 200 | `AcroRdrDCx642600322210_MUI.exe` | **FAIL** | Pattern `AcroRdrDC[0-9]+_MUI\.exe` only matches the 32-bit name (`AcroRdrDC2600322210_MUI.exe`). Every current 64-bit installer is `AcroRdrDCx64<version>_MUI.exe` and does **not** match, so the row never fires for 64-bit downloads. |

`PASS*` = passes every mechanical check but carries a documented caveat that should be fixed.

## Issues found

### 1. L251 — Adobe Acrobat Reader: pattern misses the 64-bit installer (functional bug)

- Documented filenames (winget `Adobe.Acrobat.Reader.64-bit`, versions 23.008–26.003):
  `AcroRdrDCx642600322210_MUI.exe`, `AcroRdrDCx642500121288_MUI.exe`, `AcroRdrDCx642400520421_MUI.exe`
- Current pattern: `AcroRdrDC[0-9]+_MUI\.exe` → `re.fullmatch` = **False** (after `AcroRdrDC` comes `x64`, not a digit).
- Only the 32-bit name `AcroRdrDC2600322210_MUI.exe` matches.
- **Exact fix:** change the pattern to `AcroRdrDC(x64)?[0-9]+_MUI\.exe`. Verified: matches both `AcroRdrDCx642600322210_MUI.exe` and `AcroRdrDC2600322210_MUI.exe`, and does not match `setup.exe` / `install.exe`.

### 2. L84 — DaVinci Resolve: wrong class

- `web` is defined as "the official web version" and renders an **Open website** button. DaVinci Resolve has no web version; the target `https://www.blackmagicdesign.com/products/davinciresolve` is a product marketing page.
- The note correctly says Blackmagic ships an official Linux build (AppImage/`.run`) — i.e. this is a native download, not a web app.
- **Exact fix:** either add a first-class `download` class, or (minimal change) keep `web` only as a link-out and make the wording honest: `replacement_name` → `DaVinci Resolve (Linux-Download)`, `note` → "Blackmagic liefert Resolve als offizielle Linux-Version (AppImage/.run) direkt auf der Herstellerseite; der Knopf oeffnet die Downloadseite." Point `target` at the download section. Do **not** leave it looking like a browser app.

### 3. L32 — MiKTeX: skip note contradicts its own evidence

- Note: "MiKTeX gibt es nur fuer Windows und macOS". The row's source/beleg `https://miktex.org/download` says verbatim: "MiKTeX is available for selected Linux distributions", with an apt source and explicit Fedora/Rocky instructions. FinnOS is Fedora-based (`fc44`), so the claim is wrong for the target OS.
- The skip decision itself (TeX Live from the repos) may still be defensible; only the justification is false.
- **Exact fix:** replace the note with: "MiKTeX bietet Linux-Pakete, ist aber nicht in den FinnOS-Quellen; TeX Live aus den FinnOS-Paketquellen uebernimmt dieselbe Aufgabe." Keep `skip`.

### 4. L54 — MPC-HC: false "unmaintained" claim (doubtful)

- The beleg points at `clsid2/mpc-hc` release 2.8.6; that fork is actively maintained. "MPC-HC wird nicht mehr aktiv entwickelt" is only true of the abandoned original project.
- Action (mpv) is fine, so this is a wording fix.
- **Exact fix:** "MPC-HC (clsid2-Fork) ist Windows-only; mpv ist der schlanke Linux-Player mit Hardware-Dekodierung und Tastatursteuerung."

### 5. L37 — Jupyter: understates the Linux option (doubtful)

- `org.jupyter.JupyterLab` resolves 200 on Flathub, but the note only mentions JupyterLab Desktop as a Windows client, implying no native option.
- **Exact fix:** either switch the row to `native` with target `org.jupyter.JupyterLab` and replacement "JupyterLab Desktop", or keep `web` and append "JupyterLab Desktop als Flatpak: org.jupyter.JupyterLab".

### 6. L101 — AutoCAD: weak evidence and gated source (doubtful)

- `https://www.autodesk.com/products/autocad/` returns **403** to non-browser clients (gated, not dead).
- The `beleg` (`community.chocolatey.org/packages/autocad`) does not document the `ACD_..._win_db_....7z` filename; the example comes only from the note.
- **Exact fix:** cite an Autodesk deployment/collections document or a winget manifest that actually shows the `.7z` name, or drop the `.7z` pattern and keep the documented `.sfx.exe` web installer.

### 7. L128 — Vinegar: wrong stack in the note (doubtful)

- Flathub describes Vinegar as "an open-source, configurable, fast bootstrapper for running Roblox Studio on Linux" (Wine-based). It is not the Sober (Android) stack.
- **Exact fix:** "Vinegar ist ein Wine-basierter Bootstrapper fuer Roblox Studio unter Linux."

### 8. L170 — OneDrive: target host (minor)

- `https://onedrive.com` answers 200/403 inconsistently and is a landing host; the actual web app is `https://onedrive.live.com`.
- **Exact fix:** set `target` to `https://onedrive.live.com`.

### 9. L138 — IntelliJ IDEA: pattern/target edition mismatch (minor)

- `idea-2025.3.exe` is the Ultimate installer; the target is Community. The note mentions both, so the row still works, but a user with Ultimate is offered Community.
- **Exact fix:** split into `ideaIC-...` → Community and `ideaIU-...`/`idea-...` → Ultimate, or state the edition mapping explicitly in the note.

## Verdict

**27 of 30 rows pass** (3 fail: L32, L84, L251). Of the 27, **21 pass cleanly** and **6 pass with caveats** (L37, L54, L101, L128, L138, L170). No Flathub target, `finn` target, pattern anti-collision, or dead essential source was found; the failures are one real matching bug (Acrobat 64-bit), one class-semantics error (DaVinci), and one false factual claim (MiKTeX Linux support).
