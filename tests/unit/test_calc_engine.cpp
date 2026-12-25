// Host-only regression tests for the existing C++20 immediate-arithmetic
// Calculator engine (apps/calculator/calc_engine.{hpp,cpp}). No Qt or display.

#include "calc_engine.hpp"

#include <cmath>
#include <cstdio>
#include <string>
#include <string_view>

namespace {

#define CHECK(cond)                                                        \
    do {                                                                   \
        if (!(cond)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,    \
                         __LINE__, #cond);                                 \
            return false;                                                  \
        }                                                                  \
    } while (false)

using finn::apps::CalcEngine;

void type_digits(CalcEngine& calc, std::string_view digits) {
    for (char ch : digits) {
        calc.press_digit(std::string_view(&ch, 1));
    }
}

bool test_immediate_precedence_differences() {
    // Immediate execution evaluates left-to-right at each operator boundary,
    // differing from mathematical precedence (2 + 3 * 4 = 14).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        CHECK(c.display() == "2");
        CHECK(c.expr_text() == "2 +");

        type_digits(c, "3");
        c.apply_op("×");
        CHECK(c.display() == "5");
        CHECK(c.expr_text() == "5 ×");
        CHECK(c.history().size() == 1);
        CHECK(c.history()[0].text == "2 + 3 = 5");
        CHECK(c.history()[0].value == 5.0);
        CHECK(!c.history()[0].is_error);

        type_digits(c, "4");
        c.evaluate();
        CHECK(c.display() == "20");
        CHECK(c.expr_text() == "5 × 4 =");
        CHECK(c.history().size() == 2);
        CHECK(c.history()[0].text == "5 × 4 = 20");
        CHECK(c.history()[1].text == "2 + 3 = 5");
    }

    // 10 - 2 * 3 = (10 - 2) * 3 = 24 (expression precedence gives 4).
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("-");
        type_digits(c, "2");
        c.apply_op("*");
        CHECK(c.display() == "8");
        CHECK(c.expr_text() == "8 ×");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "24");
        CHECK(c.expr_text() == "8 × 3 =");
    }

    // 8 + 4 / 2 = (8 + 4) / 2 = 6 (expression precedence gives 10).
    {
        CalcEngine c;
        type_digits(c, "8");
        c.apply_op("+");
        type_digits(c, "4");
        c.apply_op("/");
        CHECK(c.display() == "12");
        CHECK(c.expr_text() == "12 ÷");
        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "6");
        CHECK(c.expr_text() == "12 ÷ 2 =");
    }

    // 2 + 3 ^ 2 = (2 + 3)^2 = 25 (expression precedence gives 11).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.apply_op("^");
        CHECK(c.display() == "5");
        CHECK(c.expr_text() == "5 ^");
        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "25");
        CHECK(c.expr_text() == "5 ^ 2 =");
    }

    // 3 * 2 ^ 3 = (3 * 2)^3 = 216 (expression precedence gives 24).
    {
        CalcEngine c;
        type_digits(c, "3");
        c.apply_op("×");
        type_digits(c, "2");
        c.apply_op("^");
        CHECK(c.display() == "6");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "216");
    }

    // Chained exponentiation is left-associative in immediate mode:
    // 2 ^ 3 ^ 2 = (2 ^ 3) ^ 2 = 64 (right-associative gives 512).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("^");
        type_digits(c, "3");
        c.apply_op("^");
        CHECK(c.display() == "8");
        CHECK(c.expr_text() == "8 ^");
        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "64");
        CHECK(c.expr_text() == "8 ^ 2 =");
    }

    // Sign toggle negates the active operand before exponentiation:
    // 2 ± ^ 2 = (-2)^2 = 4 (expression parser -2^2 gives -4).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_unary("±");
        c.apply_op("^");
        CHECK(c.expr_text() == "-2 ^");
        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "4");

        c.clear_all();
        type_digits(c, "2");
        c.apply_op("^");
        type_digits(c, "2");
        c.apply_unary("±");
        c.evaluate();
        CHECK(c.display() == "0.25");
    }

    // Long mixed chain: ((((1 + 2) * 3) - 4) / 5) = 1.
    {
        CalcEngine c;
        type_digits(c, "1");
        c.apply_op("+");
        type_digits(c, "2");
        c.apply_op("×");
        CHECK(c.display() == "3");
        type_digits(c, "3");
        c.apply_op("−");
        CHECK(c.display() == "9");
        type_digits(c, "4");
        c.apply_op("÷");
        CHECK(c.display() == "5");
        type_digits(c, "5");
        c.evaluate();
        CHECK(c.display() == "1");
        CHECK(c.history().size() == 4);
        CHECK(c.history()[0].text == "5 ÷ 5 = 1");
        CHECK(c.history()[1].text == "9 − 4 = 5");
        CHECK(c.history()[2].text == "3 × 3 = 9");
        CHECK(c.history()[3].text == "1 + 2 = 3");
    }

    // Immediate unary ops apply to the active operand while preserving pending op:
    // 2 + 3 x² = 2 + 9 = 11 (wrapping whole expression would give 25).
    // 2 + 4 1/x = 2 + 0.25 = 2.25 (wrapping whole expression would give 1/6).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.apply_unary("x²");
        CHECK(c.display() == "9");
        CHECK(c.expr_text() == "2 +");
        c.evaluate();
        CHECK(c.display() == "11");

        c.clear_all();
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "4");
        c.apply_unary("1/x");
        CHECK(c.display() == "0.25");
        CHECK(c.expr_text() == "2 +");
        c.evaluate();
        CHECK(c.display() == "2.25");
    }

    // Unknown operators are ignored without mutating state.
    {
        CalcEngine c;
        type_digits(c, "7");
        c.apply_op("");
        c.apply_op("%");
        c.apply_op("mod");
        CHECK(c.display() == "7");
        CHECK(c.expr_text().empty());
        CHECK(!c.has_error());
    }

    return true;
}

bool test_contextual_percent_semantics() {
    // Additive percentage scales against the accumulator:
    // 200 + 10% = 200 + 20 = 220, and repeated = adds 20 again (240).
    {
        CalcEngine c;
        type_digits(c, "200");
        c.apply_op("+");
        type_digits(c, "10");
        c.apply_unary("%");
        CHECK(c.display() == "20");
        CHECK(c.expr_text() == "200 +");
        c.evaluate();
        CHECK(c.display() == "220");
        CHECK(c.expr_text() == "200 + 20 =");
        c.evaluate();
        CHECK(c.display() == "240");
        CHECK(c.expr_text() == "220 + 20 =");
    }

    // Subtractive percentage also scales against the accumulator.
    {
        CalcEngine c;
        type_digits(c, "200");
        c.apply_op("−");
        type_digits(c, "10");
        c.apply_unary("%");
        CHECK(c.display() == "20");
        c.evaluate();
        CHECK(c.display() == "180");
        c.evaluate();
        CHECK(c.display() == "160");
    }

    // Multiplicative, division, and power percentage divide the operand by 100.
    {
        CalcEngine c;
        type_digits(c, "200");
        c.apply_op("×");
        type_digits(c, "10");
        c.apply_unary("%");
        CHECK(c.display() == "0.1");
        c.evaluate();
        CHECK(c.display() == "20");
        c.evaluate();
        CHECK(c.display() == "2");

        c.clear_all();
        type_digits(c, "200");
        c.apply_op("÷");
        type_digits(c, "10");
        c.apply_unary("%");
        CHECK(c.display() == "0.1");
        c.evaluate();
        CHECK(c.display() == "2000");
        c.evaluate();
        CHECK(c.display() == "20000");

        c.clear_all();
        type_digits(c, "100");
        c.apply_op("^");
        type_digits(c, "50");
        c.apply_unary("%");
        CHECK(c.display() == "0.5");
        c.evaluate();
        CHECK(c.display() == "10");
    }

    // Standalone % sets expr_text and divides by 100.
    {
        CalcEngine c;
        type_digits(c, "50");
        c.apply_unary("%");
        CHECK(c.display() == "0.5");
        CHECK(c.expr_text() == "50%");
    }

    // Pressing % while awaiting the second operand applies it to the accumulator.
    {
        CalcEngine c;
        type_digits(c, "200");
        c.apply_op("+");
        c.apply_unary("%");
        CHECK(c.display() == "400");
        c.evaluate();
        CHECK(c.display() == "600");
    }

    return true;
}

bool test_repeated_equals_and_chaining() {
    // Repeated = on +, -, *, /, ^.
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "5");
        c.evaluate();
        CHECK(c.display() == "8");
        CHECK(c.expr_text() == "5 + 3 =");
        c.evaluate();
        CHECK(c.display() == "11");
        CHECK(c.expr_text() == "8 + 3 =");
        CHECK(c.history().size() == 3);
        CHECK(c.history()[0].text == "8 + 3 = 11");
    }

    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("−");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "7");
        c.evaluate();
        CHECK(c.display() == "4");
        c.evaluate();
        CHECK(c.display() == "1");
        c.evaluate();
        CHECK(c.display() == "-2");
    }

    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("×");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "6");
        c.evaluate();
        CHECK(c.display() == "18");
        c.evaluate();
        CHECK(c.display() == "54");
    }

    {
        CalcEngine c;
        type_digits(c, "8");
        c.apply_op("÷");
        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "4");
        c.evaluate();
        CHECK(c.display() == "2");
        c.evaluate();
        CHECK(c.display() == "1");
        c.evaluate();
        CHECK(c.display() == "0.5");
    }

    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("^");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "8");
        c.evaluate();
        CHECK(c.display() == "512");
        c.evaluate();
        CHECK(c.display() == "134217728");
    }

    // After chained 2 + 3 * 4 = 20, repeated = reuses the last binary step (* 4),
    // giving 80 and 320 (differing from expression-parser repeat + 12 giving 26).
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.apply_op("×");
        type_digits(c, "4");
        c.evaluate();
        CHECK(c.display() == "20");
        c.evaluate();
        CHECK(c.display() == "80");
        CHECK(c.expr_text() == "20 × 4 =");
        c.evaluate();
        CHECK(c.display() == "320");
        CHECK(c.expr_text() == "80 × 4 =");
    }

    // Typing a fresh operand or applying a unary op preserves last_op_/last_operand_
    // so pressing = applies the remembered binary operation to the new left operand.
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("+");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "13");

        type_digits(c, "20");
        CHECK(c.expr_text().empty());
        c.evaluate();
        CHECK(c.display() == "23");
        CHECK(c.expr_text() == "20 + 3 =");
        c.evaluate();
        CHECK(c.display() == "26");

        c.apply_unary("x²");
        CHECK(c.display() == "676");
        c.evaluate();
        CHECK(c.display() == "679");
        CHECK(c.expr_text() == "676 + 3 =");
    }

    // Sign toggle on a result participates in repeated =, and starting a new
    // operator after = replaces the repeated operation cleanly.
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "5");
        c.apply_unary("±");
        CHECK(c.display() == "-5");
        c.evaluate();
        CHECK(c.display() == "-2");

        c.apply_op("×");
        type_digits(c, "4");
        c.evaluate();
        CHECK(c.display() == "-8");
        c.evaluate();
        CHECK(c.display() == "-32");
    }

    // Decimal repeated addition preserves clean display formatting.
    {
        CalcEngine c;
        type_digits(c, "0.1");
        c.apply_op("+");
        type_digits(c, "0.2");
        c.evaluate();
        CHECK(c.display() == "0.3");
        c.evaluate();
        CHECK(c.display() == "0.5");
        c.evaluate();
        CHECK(c.display() == "0.7");
    }

    // Fresh evaluate() with no pending or previous operation is a no-op,
    // and clear_all() clears repeat state while keeping history and memory.
    {
        CalcEngine c;
        type_digits(c, "42");
        c.evaluate();
        CHECK(c.display() == "42");
        CHECK(c.expr_text().empty());
        CHECK(c.history().empty());

        CHECK(c.memory_add());
        c.apply_op("+");
        type_digits(c, "8");
        c.evaluate();
        CHECK(c.display() == "50");
        CHECK(c.history().size() == 1);

        c.clear_all();
        type_digits(c, "9");
        c.evaluate();
        CHECK(c.display() == "9");
        CHECK(c.history().size() == 1);
        CHECK(c.has_memory());
        CHECK(c.memory_value() == 42.0);
    }

    return true;
}

bool test_awaiting_operand_equals_and_operator_replacement() {
    // Pressing = while awaiting the second operand reuses the accumulator as rhs.
    {
        CalcEngine c;
        type_digits(c, "5");
        c.apply_op("+");
        c.evaluate();
        CHECK(c.display() == "10");
        CHECK(c.expr_text() == "5 + 5 =");
        c.evaluate();
        CHECK(c.display() == "15");
    }

    {
        CalcEngine c;
        type_digits(c, "5");
        c.apply_op("×");
        c.evaluate();
        CHECK(c.display() == "25");
        c.evaluate();
        CHECK(c.display() == "125");
    }

    {
        CalcEngine c;
        type_digits(c, "5");
        c.apply_op("−");
        c.evaluate();
        CHECK(c.display() == "0");
        c.evaluate();
        CHECK(c.display() == "-5");
    }

    {
        CalcEngine c;
        type_digits(c, "5");
        c.apply_op("÷");
        c.evaluate();
        CHECK(c.display() == "1");
        c.evaluate();
        CHECK(c.display() == "0.2");
    }

    {
        CalcEngine c;
        type_digits(c, "3");
        c.apply_op("^");
        c.evaluate();
        CHECK(c.display() == "27");
        c.evaluate();
        CHECK(c.display() == "19683");
    }

    // 0 ÷ = triggers 0 ÷ 0 error.
    {
        CalcEngine c;
        type_digits(c, "0");
        c.apply_op("÷");
        c.evaluate();
        CHECK(c.has_error());
        CHECK(c.display() == "Error");
        CHECK(c.expr_text() == "0 ÷ 0 =");
        CHECK(c.history().size() == 1);
        CHECK(c.history()[0].is_error);
    }

    // Chained operator followed directly by = uses the intermediate accumulator:
    // 2 + 3 × = -> (2 + 3) * (2 + 3) = 25, then = -> 125.
    {
        CalcEngine c;
        type_digits(c, "2");
        c.apply_op("+");
        type_digits(c, "3");
        c.apply_op("×");
        CHECK(c.display() == "5");
        c.evaluate();
        CHECK(c.display() == "25");
        CHECK(c.expr_text() == "5 × 5 =");
        c.evaluate();
        CHECK(c.display() == "125");
    }

    // Applying ± while awaiting the second operand negates the displayed
    // accumulator and supplies it as the right operand.
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("+");
        c.apply_unary("±");
        CHECK(c.display() == "-10");
        c.evaluate();
        CHECK(c.display() == "0");
        CHECK(c.expr_text() == "10 + -10 =");
        c.evaluate();
        CHECK(c.display() == "-10");
    }

    // Consecutive operators replace the pending operator without evaluating or
    // recording spurious intermediate history entries.
    {
        CalcEngine c;
        type_digits(c, "6");
        c.apply_op("+");
        CHECK(c.expr_text() == "6 +");
        c.apply_op("-");
        CHECK(c.expr_text() == "6 −");
        c.apply_op("*");
        CHECK(c.expr_text() == "6 ×");
        c.apply_op("/");
        CHECK(c.expr_text() == "6 ÷");
        CHECK(c.history().empty());

        type_digits(c, "2");
        c.evaluate();
        CHECK(c.display() == "3");
        CHECK(c.history().size() == 1);
        c.evaluate();
        CHECK(c.display() == "1.5");
        CHECK(c.history().size() == 2);
    }

    return true;
}

bool test_error_overflow_and_recovery() {
    // Repeated exponentiation overflow enters error, clears repeat state, and
    // refuses further operations until an explicit recovery action.
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("^");
        type_digits(c, "200");
        c.evaluate();
        CHECK(!c.has_error());

        c.evaluate();  // (1e200)^200 overflows double
        CHECK(c.has_error());
        CHECK(c.display() == "Error");
        const std::size_t err_history_count = c.history().size();
        CHECK(err_history_count == 2);
        CHECK(c.history()[0].is_error);
        CHECK(std::isnan(c.history()[0].value));

        // Operations while in error are no-ops and do not duplicate history.
        c.evaluate();
        c.apply_op("+");
        c.apply_unary("x²");
        c.apply_unary("±");
        CHECK(!c.memory_add());
        CHECK(!c.memory_subtract());
        CHECK(c.has_error());
        CHECK(c.history().size() == err_history_count);

        // Digit recovery clears error and repeat state.
        type_digits(c, "7");
        CHECK(!c.has_error());
        CHECK(c.display() == "7");
        CHECK(c.expr_text().empty());
        c.evaluate();
        CHECK(c.display() == "7");
        CHECK(c.history().size() == err_history_count);
    }

    // Division by zero during chaining stops immediately with clean expr_text.
    {
        CalcEngine c;
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "0");
        c.apply_op("+");
        CHECK(c.has_error());
        CHECK(c.display() == "Error");
        CHECK(c.expr_text() == "1 ÷ 0 =");
    }

    // Recovery via constants, MR, valid history recall, and backspace.
    {
        CalcEngine c;
        type_digits(c, "5");
        CHECK(c.memory_add());
        c.apply_op("+");
        type_digits(c, "4");
        c.evaluate();  // history: 5 + 4 = 9

        type_digits(c, "0");
        c.apply_unary("1/x");
        CHECK(c.has_error());
        CHECK(c.expr_text() == "1/x(0)");

        // Constant recovers cleanly.
        c.apply_unary("π");
        CHECK(!c.has_error());
        CHECK(c.expr_text().empty());
        CHECK(std::abs(std::stod(c.display()) - 3.141592653589793) < 1e-12);

        // Memory recall recovers cleanly.
        type_digits(c, "0");
        c.apply_unary("ln");
        CHECK(c.has_error());
        c.memory_recall();
        CHECK(!c.has_error());
        CHECK(c.display() == "5");

        // Valid history recall recovers cleanly, error item is rejected.
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "0");
        c.evaluate();
        CHECK(c.has_error());
        CHECK(!c.recall_history(0));  // error entry
        CHECK(c.has_error());
        CHECK(c.recall_history(1));   // 5 + 4 = 9
        CHECK(!c.has_error());
        CHECK(c.display() == "9");

        // Backspace recovers cleanly from error.
        type_digits(c, "90");
        c.apply_unary("tan");
        CHECK(c.has_error());
        c.backspace();
        CHECK(!c.has_error());
        CHECK(c.display() == "0");
        CHECK(c.expr_text().empty());
    }

    return true;
}

bool test_precision_input_bounds_history_and_memory() {
    // Full double precision persists across chaining and history recall.
    {
        CalcEngine c;
        type_digits(c, "1");
        c.apply_op("÷");
        type_digits(c, "3");
        c.evaluate();
        c.apply_op("×");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "1");

        c.clear_all();
        type_digits(c, "5");
        c.apply_op("+");
        CHECK(c.recall_history(1));  // 1 ÷ 3
        c.apply_op("×");
        type_digits(c, "3");
        c.evaluate();
        CHECK(c.display() == "16");
    }

    // Negative zero normalization in arithmetic, sign toggle, and memory.
    {
        CalcEngine c;
        type_digits(c, "0");
        c.apply_unary("±");
        CHECK(c.display() == "0");
        type_digits(c, "5");
        c.apply_unary("±");
        c.apply_op("×");
        type_digits(c, "0");
        c.evaluate();
        CHECK(c.display() == "0");

        type_digits(c, "5");
        CHECK(c.memory_add());
        CHECK(c.has_memory());
        CHECK(c.memory_subtract());
        CHECK(!c.has_memory());
        CHECK(c.memory_text() == "0");
    }

    // Digit input edge cases and kMaxInputChars cap.
    {
        CalcEngine c;
        c.press_digit("");
        c.press_digit("12");
        c.press_digit("a");
        CHECK(c.display() == "0");

        c.press_digit(".");
        CHECK(c.display() == "0.");
        c.press_digit(".");
        CHECK(c.display() == "0.");
        c.press_digit("5");
        CHECK(c.display() == "0.5");

        c.clear_all();
        for (int i = 0; i < 40; ++i) {
            c.press_digit("9");
        }
        CHECK(c.display().size() == CalcEngine::kMaxInputChars);
        c.press_digit(".");
        CHECK(c.display().size() == CalcEngine::kMaxInputChars);
    }

    // Backspace during digit entry, negative zero decimal, and post-result reset.
    {
        CalcEngine c;
        type_digits(c, "0.");
        c.apply_unary("±");
        type_digits(c, "5");
        CHECK(c.display() == "-0.5");
        c.backspace();
        CHECK(c.display() == "-0.");
        c.backspace();
        CHECK(c.display() == "0");

        type_digits(c, "12");
        c.apply_op("+");
        type_digits(c, "34");
        c.evaluate();
        CHECK(c.display() == "46");
        c.backspace();
        CHECK(c.display() == "0");
    }

    // Degree trig exact points and asymptotes.
    {
        CalcEngine c;
        type_digits(c, "30");
        c.apply_unary("sin");
        CHECK(c.display() == "0.5");

        c.clear_all();
        type_digits(c, "60");
        c.apply_unary("cos");
        CHECK(c.display() == "0.5");

        c.clear_all();
        type_digits(c, "90");
        c.apply_unary("cos");
        CHECK(c.display() == "0");

        c.clear_all();
        type_digits(c, "45");
        c.apply_unary("tan");
        CHECK(c.display() == "1");

        c.clear_all();
        type_digits(c, "270");
        c.apply_unary("tan");
        CHECK(c.has_error());
    }

    // History retains at most kMaxHistory (30) entries, newest first.
    {
        CalcEngine c;
        for (int i = 1; i <= 35; ++i) {
            c.clear_all();
            type_digits(c, std::to_string(i));
            c.apply_op("+");
            type_digits(c, "1");
            c.evaluate();
        }
        CHECK(c.history().size() == CalcEngine::kMaxHistory);
        CHECK(c.history().front().text == "35 + 1 = 36");
        CHECK(c.history().back().text == "6 + 1 = 7");
        CHECK(!c.recall_history(CalcEngine::kMaxHistory));
    }

    // Memory overflow guard keeps finite memory value unchanged.
    {
        CalcEngine c;
        type_digits(c, "10");
        c.apply_op("^");
        type_digits(c, "308");
        c.evaluate();
        CHECK(c.memory_add());
        CHECK(!c.memory_add());
        CHECK(std::isfinite(c.memory_value()));
        c.memory_clear();
        CHECK(!c.has_memory());
    }

    return true;
}

}  // namespace

int main() {
    if (!test_immediate_precedence_differences()) return 1;
    if (!test_contextual_percent_semantics()) return 1;
    if (!test_repeated_equals_and_chaining()) return 1;
    if (!test_awaiting_operand_equals_and_operator_replacement()) return 1;
    if (!test_error_overflow_and_recovery()) return 1;
    if (!test_precision_input_bounds_history_and_memory()) return 1;
    std::puts("calc_engine: all tests passed");
    return 0;
}
