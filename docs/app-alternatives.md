# Windows app alternatives

`assets/app-alternatives.tsv` tells FinnOS what to offer when someone opens a
Windows installer. The file is installed as
`/usr/share/finn/app-alternatives.tsv`; `finn-session` answers "is this a known
installer?" and the standalone dialog renders the suggestion.

## Columns

The file is tab-separated, one row per app, `#` starts a comment. The first
matching row wins.

| # | Column | Meaning |
|---|--------|---------|
| 1 | `pattern` | ECMAScript regex matched against the whole filename, case-insensitively (`std::regex_match`). |
| 2 | `class` | `native`, `alternative`, `finn`, `web`, or `skip`. |
| 3 | `target` | Flathub ID for `native`/`alternative`, an `apps.registry` ID for `finn`, an `https://` URL for `web`, empty for `skip`. |
| 4 | `windows_name` | The Windows program name, matching `research/top200.tsv`. |
| 5 | `replacement_name` | The name Store shows. |
| 6 | `note` | One short sentence. Mandatory for `skip`, recommended for `web` and `finn`. |
| 7 | `source` | Evidence URL: vendor download page, winget manifest, or Flathub page. |

### Classes

- **native** — the same app ships for Linux. The sheet says *Available for Linux* and offers **Install** (Flatpak).
- **alternative** — a different Linux app with the same purpose. The sheet says *Alternative to …* and offers **Install**.
- **finn** — FinnOS already ships a direct equivalent (`viewer`, `capture`). The sheet offers **Open** when the app is installed; otherwise **Install** switches to the native tab (the equivalent may not be in the catalogue on this image).
- **web** — the official web version. The sheet offers **Open website**.
- **skip** — the Windows tool is not needed on Linux (antivirus, PC cleaners, vendor driver utilities). The sheet explains why and offers no install button.

Every class keeps **Run Windows version anyway**, which starts `WIN.RUN` and
runs the installer under `finn-win` / Wine. An installer with no row, and any
file inside `~/.local/share/finn/wine`, goes straight to `finn-win` as before.

## Patterns

Version numbers and architectures are placeholders, never literals:

```
vlc-[0-9.]+-win(32|64)\.exe
Firefox Setup [0-9.]+\.exe
DiscordSetup\.exe
```

Browser-style duplicate suffixes are removed before matching, so
`Firefox Setup 162.0 (1).exe` matches the Firefox row. Patterns must not match
`setup.exe` or `install.exe`; the validator rejects those, and the unit test
covers `chromedriver.exe` and `my-vlc.exe` as non-matches.

## Evidence

`research/top200.tsv` is the frozen Top-200 list: rank, name, manufacturer,
two independent source URLs, and the date. Each app has a row in the TSV.
`research/R1.tsv` … `R10.tsv` hold the per-area research including the
`verifiziert`/`beleg` columns; `research/flathub-check.json` records the live
Flathub check. Filenames come from vendor download pages or the
`microsoft/winget-pkgs` manifests (MIT).

## Validation

```sh
tools/check-app-alternatives.py
```

The validator checks the seven columns, the five classes, Python regex
compilation, Flathub ID shape, `finn` targets against `apps.registry`, `web`
URLs, mandatory `skip` notes, duplicate patterns with different replacement
names, and Top-200 coverage. `make lint` runs it. `tests/unit/test_app_suggest`
checks the C++ matcher, including the real fixture names used in the sheet.
