# Notes & Calculator: Data Safety and Math Semantics

This document describes the core architecture, data-loss protections, and numerical semantics of **Notes** (`apps/notes`, binary `finn-notes`) and **Calculator** (`apps/calculator`, binary `finn-calculator`).

Both applications separate their Qt-free C++20 logic (`apps/notes/notes_core.{hpp,cpp}` and `apps/calculator/calc_engine.{hpp,cpp}`) from their thin Qt 6 `QObject` bridges (`NotesController`, `CalcController`) and FinnUI QML views (`NotesApp.qml`, `CalculatorApp.qml`) so every storage and arithmetic invariant can be compiled and tested directly on hosts without Qt or a display.

---

## 1. Notes (`apps/notes`)

### Storage & Data-Loss Guarantees
- **Atomic writes (`atomic_write_file`)**: Saves write to a hidden sibling temporary file (`mkstemp`), preserve existing file permissions (`fchmod`), `fsync` the descriptor, and atomically replace the target via `rename()`. On any write or permission error, the temporary file is unlinked and the existing file on disk remains untouched; `dirty` stays `true` and an error toast is emitted.
- **Symlink & line-ending preservation**: Saving an external symlink resolves the symlink target so the symlink itself is not overwritten. External files that consistently use CRLF (`\r\n`) are normalized to LF (`\n`) for editing and restored to CRLF on save.
- **No-clobber renames & extension preservation**: Renaming a managed note verifies the target filename does not already exist and uses non-overwriting `link()` + `unlink()` (with an existence-checked fallback on filesystems without hard links). If a note with the target name already exists, `saveActive()` refuses to overwrite it and reports an error. Existing extensions (`.txt`, `.md`) are preserved instead of rewriting `.txt` files to `.md`.
- **Unique note creation (`O_CREAT | O_EXCL`)**: `createNote()` allocates `Note-YYYYMMDD-HHMMSS.md` (appending `-2`, `-3`, … on collision) with `O_EXCL` so repeated clicks within the same second cannot overwrite an existing note.
- **Saving from an empty list**: If all notes are deleted and the user types new content, `saveActive()` allocates a fresh managed `.md` file rather than silently dropping the save.
- **External file isolation & delete safety**: Opening an external file outside `~/Documents/FinnNotes` clears `activeId` and marks `isExternal = true`. `deleteActive()` refuses to delete external files (preventing deletion of a same-named managed note) and verifies `std::filesystem::remove()` before clearing state. Managed note deletion requires an inline confirmation banner in `NotesApp.qml`.
- **Path validation**: `openNote()` rejects path separators, control characters, `.`/`..`, and hidden filenames (leading `.`). `sanitize_note_title()` strips separators, control characters, and leading dots so notes cannot vanish from the directory listing.
- **Unsaved-changes protection**: `NotesApp.qml` connects to the real `NotesCtrl.activeChanged` signal (guarding against spurious dirtying during programmatic text sync), resynchronizes `activeNavId`, ignores re-clicks on the currently open managed note, and shows an inline Save / Discard / Cancel banner when switching notes, creating a note, or closing the window with unsaved changes.
- **CLI target parsing (`parse_cli_open_target`)**: Skips `FinnQmlApp` value flags (`--width`, `--height`, `--form-factor`, `-f`, `--screenshot`, `--screenshot-delay`, `--open`), supports `--` for literal paths beginning with `-`, and decodes `file://` URLs including percent-encoded characters.
- **Literal Find & Replace**: `countMatches()` and `replaceAll()` share one literal, non-regex C++ implementation with an explicit `Aa` case-sensitivity toggle in the Find bar, ensuring the match count and replacement count always agree and metacharacters (`.*+?$1`) are treated literally.

---

## 2. Calculator (`apps/calculator`)

### Numerical & State-Machine Semantics
- **Locale-independent formatting & precision**: `CalcEngine` formats and parses numbers using `std::locale::classic()` (immune to `LC_NUMERIC` comma decimals), normalizes `-0` to `0`, and displays up to 14 significant digits (`0.1 + 0.2 = 0.3`, while preserving 13- and 14-digit integers without premature 12-digit truncation).
- **Full internal IEEE-754 precision**: Computed results, constants (`π`, `e`), memory recall (`MR`), and history entries retain their exact `double` value internally alongside the formatted display string, so chained operations such as `1 ÷ 3 = × 3 =` evaluate to `1`, `√2` followed by `x²` evaluates to `2`, and `ln(e)` evaluates to `1`.
- **Exact degree trigonometry & asymptotes**: Angles in `sin`, `cos`, and `tan` are reduced modulo `360°` without losing precision on small negative values. Cardinal angles return exact values (`cos(90°) = 0`, `sin(180°) = 0`, `tan(45°) = 1`), and odd multiples of `90°` (`tan(90°)`, `tan(270°)`, `tan(-90°)`) enter the `Error` state instead of returning large finite floating-point artifacts.
- **Distinct digit-replace vs. operand-ready state**: `replace_on_digit_` and `awaiting_operand_` are tracked independently. Pressing an operator twice replaces the pending operator (`5 + × 3 = 15`), while unary operations, constants (`π`, `e`), `MR`, and history recall supply a valid operand so subsequent binary operators chain cleanly (`5 + √9 × 2 = 16`, `5 + MR × 2`).
- **Sign toggle (`±`) & backspace**: Toggling `±` during digit entry flips the leading minus sign in place without terminating digit entry (`12 ± 3` produces `-123`, and `0. ± 5` produces `-0.5`). Backspace never leaves a bare `"-"` or `"-0"`; deleting the last digit resets cleanly to `"0"`.
- **Contextual `%` operator**: Standalone `%` and `%` with `×`/`÷`/`^` compute `x / 100`. With pending `+` or `−`, `%` computes `accumulator * (x / 100)` (`200 + 10% = 220`, `200 − 10% = 180`).
- **Repeat `=` & power `^`**: Pressing `=` repeatedly reapplies the last binary operator and operand (`5 + 2 = = =` yields `7, 9, 11`). The keyboard handler supports `^` and `%` in addition to digits, basic operators, `Enter`/`=`, `Backspace`, and `Esc`/`Delete`/`C`, while ignoring `Ctrl`/`Alt`/`Meta` shortcut combinations and restoring keypad focus after button clicks and mode switches.
- **Error isolation & memory/history safety**: Division by zero, negative square roots, non-positive logarithms, `1/0`, `tan(90° + 180°k)`, and non-finite overflow enter an explicit `Error` state that refuses further binary/unary chaining (`1 ÷ 0 +` stops at `Error` rather than chaining `"Error +"`). `M+` refuses errors and overflow; history recall restores the previous keypad mode (`standard` or `scientific`) and refuses error entries.

---

## 3. Verification

Run the dedicated host test suite without a display or Qt installation:

```sh
python3 -B -m unittest -v tests/test_editor_math.py
```

`tests/test_editor_math.py` compiles and runs `apps/notes/notes_core.cpp` and `apps/calculator/calc_engine.cpp` with `-std=c++20 -Wall -Wextra -Wpedantic -Werror` (and ASan/UBSan when supported by the host toolchain) in a temporary directory, and verifies QML/CMake wiring. Full Qt 6 linking and live Wayland UI testing require a Linux/FinnOS environment with Qt 6 installed.
