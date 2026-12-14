"""Correctness and data-loss regression tests for Notes and Calculator.

Compiles and executes the pure C++20 backends (`apps/notes/notes_core.cpp` and
`apps/calculator/calc_engine.cpp`) in a temporary directory (never writing into
the checkout) and verifies QML/CMake wiring without requiring a display or Qt.
"""

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
NOTES_DIR = ROOT / "apps" / "notes"
CALC_DIR = ROOT / "apps" / "calculator"


def _find_cxx():
    for candidate in (os.environ.get("CXX"), "c++", "clang++", "g++"):
        if candidate and shutil.which(candidate):
            return candidate
    return None


def _compile_and_run_cpp(test_source: str, extra_sources: list[Path], include_dirs: list[Path]):
    cxx = _find_cxx()
    if not cxx:
        raise unittest.SkipTest("No C++20 compiler available on PATH")

    with tempfile.TemporaryDirectory(prefix="finn-editor-math-") as td:
        td_path = Path(td)
        driver = td_path / "driver.cpp"
        binary = td_path / "driver"
        driver.write_text(test_source, encoding="utf-8")

        base_cmd = [
            cxx,
            "-std=c++20",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Werror",
        ]
        for inc in include_dirs:
            base_cmd.append(f"-I{inc}")
        base_cmd.extend([str(driver), *[str(s) for s in extra_sources], "-o", str(binary)])

        # Prefer ASan/UBSan when the host toolchain supports it.
        san_cmd = base_cmd[:4] + ["-fsanitize=address,undefined", "-fno-omit-frame-pointer"] + base_cmd[4:]
        comp = subprocess.run(san_cmd, capture_output=True, text=True, check=False)
        if comp.returncode != 0 and ("fsanitize" in comp.stderr or "asan" in comp.stderr.lower()):
            comp = subprocess.run(base_cmd, capture_output=True, text=True, check=False)
        if comp.returncode != 0:
            raise AssertionError(
                f"C++ compilation failed (exit {comp.returncode}):\nSTDOUT:\n{comp.stdout}\nSTDERR:\n{comp.stderr}"
            )

        run = subprocess.run([str(binary)], capture_output=True, text=True, check=False)
        if run.returncode != 0:
            raise AssertionError(
                f"C++ test binary failed (exit {run.returncode}):\nSTDOUT:\n{run.stdout}\nSTDERR:\n{run.stderr}"
            )


NOTES_CPP_HARNESS = r"""
#include "notes_core.hpp"

#include <cassert>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <sys/stat.h>
#include <unistd.h>

namespace fs = std::filesystem;
using namespace finn::apps;

static std::string read_raw(const fs::path& p) {
    std::ifstream ifs(p, std::ios::binary);
    std::ostringstream oss;
    oss << ifs.rdbuf();
    return oss.str();
}

static void write_raw(const fs::path& p, const std::string& data) {
    std::ofstream ofs(p, std::ios::binary | std::ios::trunc);
    ofs.write(data.data(), static_cast<std::streamsize>(data.size()));
    ofs.close();
}

int main() {
    // 1. CLI argument parsing must skip FinnQmlApp value flags, handle `--`, and decode file:// URLs.
    {
        const char* argv1[] = {"finn-notes", "--width", "900", "--height", "600",
                               "--form-factor", "tablet", "--screenshot", "/tmp/shot.png",
                               "/tmp/real-note.md"};
        assert(parse_cli_open_target(10, argv1) == "/tmp/real-note.md");

        const char* argv2[] = {"finn-notes", "-f", "mobile", "--dark", "--open", "panel"};
        assert(parse_cli_open_target(6, argv2).empty());

        const char* argv3[] = {"finn-notes", "--", "-leading-dash.md"};
        assert(parse_cli_open_target(3, argv3) == "-leading-dash.md");

        const char* argv4[] = {"finn-notes", "file:///home/user/My%20Notes%20%231.md"};
        assert(parse_cli_open_target(2, argv4) == "/home/user/My Notes #1.md");

        const char* argv5[] = {"finn-notes", "file://localhost/tmp/test%2Bfile.txt"};
        assert(parse_cli_open_target(2, argv5) == "/tmp/test+file.txt");
    }

    // 2. Sanitization & note ID validation.
    {
        assert(!is_valid_note_id(""));
        assert(!is_valid_note_id("."));
        assert(!is_valid_note_id(".."));
        assert(!is_valid_note_id(".hidden.md"));
        assert(!is_valid_note_id("../escape.md"));
        assert(!is_valid_note_id("/etc/passwd"));
        assert(!is_valid_note_id("sub/dir.md"));
        assert(!is_valid_note_id("sub\\dir.md"));
        assert(is_valid_note_id("v1.2.md"));
        assert(is_valid_note_id("shopping.txt"));

        assert(sanitize_note_title("  ...hidden/name\\test  ") == "hiddennametest");
        assert(sanitize_note_title("   ...   ") == "Untitled");
        assert(sanitize_note_title("Release v1.2") == "Release v1.2");
        assert(note_stem("v1.2.md") == "v1.2");
        assert(note_extension("v1.2.md") == ".md");
        assert(note_extension("shopping.txt") == ".txt");
        assert(note_extension("noext") == ".md");
    }

    // 3. Word/line counters and literal Find & Replace consistency.
    {
        assert(count_words("") == 0);
        assert(count_words("   \t\n  ") == 0);
        assert(count_words("one two\nthree\tfour") == 4);
        assert(count_lines("") == 1);
        assert(count_lines("a\nb\nc") == 3);

        assert(count_matches("Hello hello HELLO", "hello", false) == 3);
        assert(count_matches("Hello hello HELLO", "hello", true) == 1);

        auto [r1, c1] = replace_all("Hello hello HELLO", "hello", "hi", false);
        assert(c1 == 3 && r1 == "hi hi hi");

        auto [r2, c2] = replace_all("Hello hello HELLO", "hello", "hi", true);
        assert(c2 == 1 && r2 == "Hello hi HELLO");

        // Regex metacharacters and $1 replacement tokens must stay strictly literal.
        auto [r3, c3] = replace_all("price is $1.00 (a+b.*)", "a+b.*", "$1$$&", false);
        assert(c3 == 1 && r3 == "price is $1.00 ($1$$&)");
    }

    // Create isolated temporary storage directory.
    const fs::path base = fs::temp_directory_path() / ("finn-notes-test-" + std::to_string(::getpid()));
    std::error_code ec;
    fs::remove_all(base, ec);
    fs::create_directories(base / "notes");
    fs::create_directories(base / "external");

    {
        NotesStore store(base / "notes");
        assert(store.active_id() == "Welcome.md");
        assert(!store.dirty());

        // 4. Same-second create_note calls must never overwrite existing files.
        auto c1 = store.create_note("20261214-075000");
        assert(c1.ok && store.active_id() == "Note-20261214-075000.md");
        store.set_active_content("First note body");
        assert(store.save_active().ok);

        auto c2 = store.create_note("20261214-075000");
        assert(c2.ok && store.active_id() == "Note-20261214-075000-2.md");
        assert(read_raw(base / "notes" / "Note-20261214-075000.md") == "First note body");

        auto c3 = store.create_note("20261214-075000");
        assert(c3.ok && store.active_id() == "Note-20261214-075000-3.md");

        // 5. Clicking the already-active note while dirty must NOT wipe unsaved edits.
        store.set_active_content("Unsaved draft edits");
        assert(store.dirty());
        assert(store.open_note(store.active_id()).ok);
        assert(store.active_content() == "Unsaved draft edits");
        assert(store.dirty());

        // 6. Path traversal in open_note must be rejected without clobbering active state.
        assert(!store.open_note("../external/secret.md").ok);
        assert(!store.open_note("/etc/passwd").ok);
        assert(store.active_content() == "Unsaved draft edits");

        // 7. Rename collision must REFUSE to overwrite another existing note!
        const std::string welcome_before = read_raw(base / "notes" / "Welcome.md");
        store.set_active_title("Welcome");
        auto collide = store.save_active();
        assert(!collide.ok);
        assert(store.dirty());
        assert(store.active_id() == "Note-20261214-075000-3.md");
        assert(read_raw(base / "notes" / "Welcome.md") == welcome_before);

        // Non-colliding rename succeeds and removes old filename.
        store.set_active_title("Renamed Draft");
        auto renamed = store.save_active();
        assert(renamed.ok);
        assert(store.active_id() == "Renamed Draft.md");
        assert(!fs::exists(base / "notes" / "Note-20261214-075000-3.md"));
        assert(read_raw(base / "notes" / "Renamed Draft.md") == "Unsaved draft edits");

        // 8. Saving a .txt note must preserve .txt extension and NOT clobber a .md note!
        write_raw(base / "notes" / "shopping.txt", "milk\neggs\n");
        write_raw(base / "notes" / "shopping.md", "# Markdown Shopping\n");
        store.refresh_list();
        assert(store.open_note("shopping.txt").ok);
        assert(store.active_title() == "shopping");
        store.set_active_content("milk\neggs\nbread\n");
        assert(store.save_active().ok);
        assert(store.active_id() == "shopping.txt");
        assert(read_raw(base / "notes" / "shopping.txt") == "milk\neggs\nbread\n");
        assert(read_raw(base / "notes" / "shopping.md") == "# Markdown Shopping\n");

        // 9. External file isolation: same basename as a managed note must NEVER delete managed note!
        const fs::path ext_welcome = base / "external" / "Welcome.md";
        write_raw(ext_welcome, "line1\r\nline2\r\n");
        assert(store.open_external_file(ext_welcome).ok);
        assert(store.is_external());
        assert(store.active_id().empty());
        assert(store.active_uses_crlf());
        assert(store.active_content() == "line1\nline2\n");

        // Delete on external file must be refused and touch neither file.
        auto del_ext = store.delete_active();
        assert(!del_ext.ok);
        assert(fs::exists(ext_welcome));
        assert(read_raw(base / "notes" / "Welcome.md") == welcome_before);

        // Saving external CRLF file preserves CRLF line endings.
        store.set_active_content("line1\nline2\nline3\n");
        assert(store.save_active().ok);
        assert(read_raw(ext_welcome) == "line1\r\nline2\r\nline3\r\n");

        // 10. Symlink target preservation on external atomic save.
        const fs::path real_target = base / "external" / "real.txt";
        const fs::path sym_target = base / "external" / "link.txt";
        write_raw(real_target, "before");
        fs::create_symlink(real_target, sym_target);
        assert(store.open_external_file(sym_target).ok);
        store.set_active_content("after");
        assert(store.save_active().ok);
        assert(fs::is_symlink(sym_target));
        assert(read_raw(real_target) == "after");

        // 11. Replace all updates active content and marks dirty consistently.
        const int rep = store.replace_all_in_active("AFTER", "UPDATED", false);
        assert(rep == 1);
        assert(store.active_content() == "UPDATED");
        assert(store.dirty());
    }

    // 12. Deleting the last managed note and typing new text must save cleanly to a new file.
    {
        const fs::path solo_dir = base / "solo";
        fs::create_directories(solo_dir);
        NotesStore solo(solo_dir);
        assert(solo.active_id() == "Welcome.md");
        assert(solo.delete_active().ok);
        assert(solo.active_id().empty());
        assert(solo.notes().empty());

        solo.set_active_content("Recovered after deleting last note");
        assert(solo.dirty());
        auto saved = solo.save_active();
        assert(saved.ok);
        assert(!solo.active_id().empty());
        assert(!solo.dirty());
        assert(read_raw(solo_dir / solo.active_id()) == "Recovered after deleting last note");
    }

    // 13. Atomic write failure on read-only directory must not truncate existing file.
    if (::geteuid() != 0) {
        const fs::path ro_dir = base / "readonly";
        fs::create_directories(ro_dir);
        const fs::path target = ro_dir / "keep.md";
        write_raw(target, "original intact bytes");
        ::chmod(ro_dir.c_str(), 0555);
        std::string err;
        const bool ok = atomic_write_file(target, "new bytes", &err);
        ::chmod(ro_dir.c_str(), 0755);
        assert(!ok);
        assert(read_raw(target) == "original intact bytes");
    }

    fs::remove_all(base, ec);
    std::cout << "notes_core OK\n";
    return 0;
}
"""

CALC_CPP_HARNESS = r"""
#include "calc_engine.hpp"

#include <cassert>
#include <cmath>
#include <iostream>
#include <string>

using namespace finn::apps;

static void type_digits(CalcEngine& c, const std::string& s) {
    for (char ch : s) {
        c.press_digit(std::string(1, ch));
    }
}

int main() {
    // 1. Floating-point cleanliness & high-precision integer display (no 12-digit truncation).
    {
        CalcEngine c;
        type_digits(c, "0.1");
        c.apply_op("+");
        type_digits(c, "0.2");
        c.evaluate();
        assert(c.display() == "0.3");

        c.clear_all();
        type_digits(c, "0.3");
        c.apply_op("−");
        type_digits(c, "0.1");
        c.evaluate();
        assert(c.display() == "0.2");

        c.clear_all();
        type_digits(c, "1234567890123");
        c.apply_op("+");
        type_digits(c, "1");
        c.evaluate();
        assert(c.display() == "1234567890124");
    }

    // 2. Full internal precision preserved across chained ops and unary ops.
    {
        CalcEngine c;
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "3");
        c.evaluate();
        c.apply_op("×");
        type_digits(c, "3");
        c.evaluate();
        assert(c.display() == "1");

        c.clear_all();
        type_digits(c, "2");
        c.apply_unary("√");
        c.apply_unary("x²");
        assert(c.display() == "2");

        c.clear_all();
        c.apply_unary("e");
        c.apply_unary("ln");
        assert(c.display() == "1");
    }

    // 3. Degree trig exactness & asymptotes (tan 90°/270°/-90° MUST be Error, cos 90° MUST be 0).
    {
        CalcEngine c;
        type_digits(c, "90");
        c.apply_unary("tan");
        assert(c.has_error() && c.display() == "Error");

        c.clear_all();
        type_digits(c, "270");
        c.apply_unary("tan");
        assert(c.has_error() && c.display() == "Error");

        c.clear_all();
        type_digits(c, "90");
        c.apply_unary("±");
        c.apply_unary("tan");
        assert(c.has_error() && c.display() == "Error");

        c.clear_all();
        type_digits(c, "450");
        c.apply_unary("tan");
        assert(c.has_error() && c.display() == "Error");

        c.clear_all();
        type_digits(c, "90");
        c.apply_unary("cos");
        assert(!c.has_error() && c.display() == "0");

        c.clear_all();
        type_digits(c, "180");
        c.apply_unary("sin");
        assert(!c.has_error() && c.display() == "0");

        c.clear_all();
        type_digits(c, "360");
        c.apply_unary("sin");
        assert(!c.has_error() && c.display() == "0");

        c.clear_all();
        type_digits(c, "180");
        c.apply_unary("tan");
        assert(!c.has_error() && c.display() == "0");

        c.clear_all();
        type_digits(c, "45");
        c.apply_unary("tan");
        assert(!c.has_error() && c.display() == "1");

        c.clear_all();
        type_digits(c, "30");
        c.apply_unary("sin");
        assert(!c.has_error() && c.display() == "0.5");

        c.clear_all();
        type_digits(c, "60");
        c.apply_unary("cos");
        assert(!c.has_error() && c.display() == "0.5");
    }

    // 4. Chaining after unary ops, constants, MR, and history recall must NOT drop pending op!
    {
        CalcEngine c;
        // 5 + √9 × 2 = 16
        type_digits(c, "5");
        c.apply_op("+");
        type_digits(c, "9");
        c.apply_unary("√");
        c.apply_op("×");
        type_digits(c, "2");
        c.evaluate();
        assert(c.display() == "16");

        // 5 + MR × 2 = 30 (with M = 10)
        c.clear_all();
        type_digits(c, "10");
        assert(c.memory_add());
        c.clear_all();
        type_digits(c, "5");
        c.apply_op("+");
        c.memory_recall();
        c.apply_op("×");
        type_digits(c, "2");
        c.evaluate();
        assert(c.display() == "30");

        // 2 + π × 2
        c.clear_all();
        type_digits(c, "2");
        c.apply_op("+");
        c.apply_unary("π");
        c.apply_op("×");
        type_digits(c, "2");
        c.evaluate();
        assert(std::abs(std::stod(c.display()) - (2.0 + 3.14159265358979323846) * 2.0) < 1e-10);
    }

    // 5. Sign toggle (±) during digit entry and backspace edge cases.
    {
        CalcEngine c;
        type_digits(c, "12");
        c.apply_unary("±");
        type_digits(c, "3");
        assert(c.display() == "-123");

        // 5 + (-3) + 1 = 3
        c.clear_all();
        type_digits(c, "5");
        c.apply_op("+");
        type_digits(c, "3");
        c.apply_unary("±");
        c.apply_op("+");
        type_digits(c, "1");
        c.evaluate();
        assert(c.display() == "3");

        // Backspace on "-5" must become "0", never bare "-"!
        c.clear_all();
        type_digits(c, "5");
        c.apply_unary("±");
        assert(c.display() == "-5");
        c.backspace();
        assert(c.display() == "0" && !c.has_error());

        // Negative decimal entry and backspace: 0 . ± 5 -> -0.5 -> -0. -> 0
        c.clear_all();
        type_digits(c, "0.");
        c.apply_unary("±");
        type_digits(c, "5");
        assert(c.display() == "-0.5");
        c.backspace();
        assert(c.display() == "-0.");
        c.backspace();
        assert(c.display() == "0");
    }

    // 6. Error state must NOT coerce to 0 or chain "Error + 5 = Error".
    {
        CalcEngine c;
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "0");
        c.apply_op("+");  // triggers division by zero during chaining
        assert(c.has_error());
        assert(c.display() == "Error");
        assert(c.expr_text() == "1 ÷ 0 =");  // NOT "Error +"!
        assert(!c.memory_add());  // M+ refuses error

        // Pressing operators while in Error stays in Error.
        c.apply_op("+");
        assert(c.has_error() && c.display() == "Error");

        // Typing a digit recovers cleanly.
        type_digits(c, "7");
        assert(!c.has_error() && c.display() == "7" && c.expr_text().empty());

        // Domain errors: √(-4), ln(0), log(-1), 1/0, (-2)^0.5
        c.clear_all();
        type_digits(c, "4");
        c.apply_unary("±");
        c.apply_unary("√");
        assert(c.has_error());

        c.clear_all();
        type_digits(c, "0");
        c.apply_unary("ln");
        assert(c.has_error());

        c.clear_all();
        type_digits(c, "1");
        c.apply_unary("±");
        c.apply_unary("log");
        assert(c.has_error());

        c.clear_all();
        type_digits(c, "0");
        c.apply_unary("1/x");
        assert(c.has_error());

        c.clear_all();
        type_digits(c, "2");
        c.apply_unary("±");
        c.apply_op("^");
        type_digits(c, "0.5");
        c.evaluate();
        assert(c.has_error());
    }

    // 7. Contextual % semantics.
    {
        CalcEngine c;
        type_digits(c, "50");
        c.apply_unary("%");
        assert(c.display() == "0.5");

        c.clear_all();
        type_digits(c, "200");
        c.apply_op("+");
        type_digits(c, "10");
        c.apply_unary("%");
        assert(c.display() == "20");
        c.evaluate();
        assert(c.display() == "220");

        c.clear_all();
        type_digits(c, "200");
        c.apply_op("−");
        type_digits(c, "10");
        c.apply_unary("%");
        c.evaluate();
        assert(c.display() == "180");

        c.clear_all();
        type_digits(c, "200");
        c.apply_op("×");
        type_digits(c, "10");
        c.apply_unary("%");
        c.evaluate();
        assert(c.display() == "20");
    }

    // 8. Operator replacement, repeat `=`, power `^`, stale expr_text clearing, and history recall.
    {
        CalcEngine c;
        type_digits(c, "5");
        c.apply_op("+");
        c.apply_op("×");  // switch pending operator without evaluating 5 + 5
        type_digits(c, "3");
        c.evaluate();
        assert(c.display() == "15");

        // Repeat `=`: 15 × 3 = 45, 45 × 3 = 135
        c.evaluate();
        assert(c.display() == "45");
        c.evaluate();
        assert(c.display() == "135");

        // Typing a fresh digit after `=` clears stale expr_text.
        type_digits(c, "2");
        assert(c.expr_text().empty());
        c.apply_op("^");
        type_digits(c, "10");
        c.evaluate();
        assert(c.display() == "1024");

        // Error history item cannot be recalled.
        c.clear_all();
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "0");
        c.evaluate();
        assert(c.history().front().is_error);
        assert(!c.recall_history(0));

        // Valid history item (1 ÷ 3) recalls full precision and participates in chaining!
        c.clear_all();
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "3");
        c.evaluate();
        c.clear_all();
        type_digits(c, "5");
        c.apply_op("+");
        assert(c.recall_history(0));  // recalls exact 1/3
        c.apply_op("×");
        type_digits(c, "3");
        c.evaluate();
        assert(c.display() == "16");  // (5 + 1/3) * 3 = 16!

        // Typing a digit after history recall replaces it instead of appending.
        assert(c.recall_history(0));
        type_digits(c, "4");
        assert(c.display() == "4");
    }

    // 9. Memory overflow guard.
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("^");
        type_digits(c, "308");
        c.evaluate();
        assert(!c.has_error());
        assert(c.memory_add());
        assert(!c.memory_add());  // 2e308 overflows double -> refused!
        assert(std::isfinite(c.memory_value()));
    }

    std::cout << "calc_engine OK\n";
    return 0;
}
"""


class NotesAndCalculatorCoreTest(unittest.TestCase):
    def test_notes_core_storage_and_text_invariants(self):
        _compile_and_run_cpp(
            NOTES_CPP_HARNESS,
            extra_sources=[NOTES_DIR / "notes_core.cpp"],
            include_dirs=[NOTES_DIR],
        )

    def test_calculator_engine_math_and_state_invariants(self):
        _compile_and_run_cpp(
            CALC_CPP_HARNESS,
            extra_sources=[CALC_DIR / "calc_engine.cpp"],
            include_dirs=[CALC_DIR],
        )


class NotesAndCalculatorWiringTest(unittest.TestCase):
    def test_notes_qml_connects_to_real_signal_and_guards_data_loss(self):
        qml = (NOTES_DIR / "ui" / "NotesApp.qml").read_text(encoding="utf-8")
        hpp = (NOTES_DIR / "notes_controller.hpp").read_text(encoding="utf-8")
        cmake = (NOTES_DIR / "CMakeLists.txt").read_text(encoding="utf-8")

        # Must connect to activeChanged (the real signal), never nonexistent activeContentChanged.
        self.assertNotIn("onActiveContentChanged", qml)
        self.assertIn("function onActiveChanged()", qml)
        self.assertIn("void activeChanged();", hpp)

        # Unsaved-changes guard on window close, note switch, and new note.
        self.assertIn("onClosing:", qml)
        self.assertIn("close.accepted = false", qml)
        self.assertIn("requestOpenNote", qml)
        self.assertIn("requestCreateNote", qml)
        self.assertIn("saveAndContinue", qml)

        # Delete confirmation and external-file delete disablement.
        self.assertIn("confirmDelete", qml)
        self.assertIn("!NotesCtrl.isExternal", qml)

        # Find & Replace uses shared C++ backend with case-sensitivity toggle.
        self.assertIn("NotesCtrl.countMatches", qml)
        self.assertIn("NotesCtrl.replaceAll", qml)
        self.assertIn("matchCase", qml)

        # CMake builds all sources.
        for src in ("notes_core.hpp", "notes_core.cpp", "notes_controller.hpp", "notes_controller.cpp"):
            self.assertIn(src, cmake)

    def test_calculator_qml_delegates_to_controller_and_handles_keys(self):
        qml = (CALC_DIR / "ui" / "CalculatorApp.qml").read_text(encoding="utf-8")
        hpp = (CALC_DIR / "calc_controller.hpp").read_text(encoding="utf-8")
        main_cpp = (CALC_DIR / "main.cpp").read_text(encoding="utf-8")
        cmake = (CALC_DIR / "CMakeLists.txt").read_text(encoding="utf-8")

        self.assertIn("CalcCtrl", main_cpp)
        self.assertIn("CalcCtrl.display", qml)
        self.assertIn("CalcCtrl.recallHistory(index)", qml)
        self.assertIn('ev.text === "^"', qml)
        self.assertIn('ev.text === "%"', qml)
        self.assertIn("lastKeypadMode", qml)
        self.assertIn("keypad.forceActiveFocus()", qml)
        self.assertIn("Q_PROPERTY(QString display READ display NOTIFY stateChanged)", hpp)

        for src in ("calc_engine.hpp", "calc_engine.cpp", "calc_controller.hpp", "calc_controller.cpp"):
            self.assertIn(src, cmake)


if __name__ == "__main__":
    unittest.main()
