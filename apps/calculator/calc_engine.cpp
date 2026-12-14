// Pure C++20 zero-Qt calculator state machine and math engine implementation.

#include "calc_engine.hpp"

#include <cmath>
#include <iomanip>
#include <limits>
#include <locale>
#include <numbers>
#include <sstream>

namespace finn::apps {

namespace {

constexpr double kDegToRad = std::numbers::pi / 180.0;

double quiet_nan() {
    return std::numeric_limits<double>::quiet_NaN();
}

double normalize_zero(double v) {
    return (v == 0.0) ? 0.0 : v;
}

double parse_c_double(std::string_view s) {
    if (s.empty()) return quiet_nan();
    std::istringstream iss{std::string(s)};
    iss.imbue(std::locale::classic());
    double v = 0.0;
    if (!(iss >> v)) return quiet_nan();
    char trailing = '\0';
    if (iss >> trailing) return quiet_nan();
    return v;
}

std::string normalize_op(std::string_view raw) {
    if (raw == "+") return "+";
    if (raw == "-" || raw == "−") return "−";
    if (raw == "*" || raw == "×") return "×";
    if (raw == "/" || raw == "÷") return "÷";
    if (raw == "^") return "^";
    return {};
}

double compute_binary(double lhs, std::string_view op, double rhs) {
    if (op == "+") return lhs + rhs;
    if (op == "−") return lhs - rhs;
    if (op == "×") return lhs * rhs;
    if (op == "÷") return (rhs == 0.0) ? quiet_nan() : (lhs / rhs);
    if (op == "^") return std::pow(lhs, rhs);
    return quiet_nan();
}

double trig_sin_deg(double deg) {
    const double m = std::fmod(deg, 360.0);
    if (m == 0.0 || m == 180.0 || m == -180.0) return 0.0;
    if (m == 90.0 || m == -270.0) return 1.0;
    if (m == -90.0 || m == 270.0) return -1.0;
    return std::sin(m * kDegToRad);
}

double trig_cos_deg(double deg) {
    const double m = std::fmod(deg, 360.0);
    if (m == 90.0 || m == -90.0 || m == 270.0 || m == -270.0) return 0.0;
    if (m == 0.0) return 1.0;
    if (m == 180.0 || m == -180.0) return -1.0;
    return std::cos(m * kDegToRad);
}

double trig_tan_deg(double deg) {
    const double m = std::fmod(deg, 360.0);
    if (m == 90.0 || m == -90.0 || m == 270.0 || m == -270.0) return quiet_nan();
    if (m == 0.0 || m == 180.0 || m == -180.0) return 0.0;
    if (m == 45.0 || m == -315.0 || m == 225.0 || m == -135.0) return 1.0;
    if (m == -45.0 || m == 315.0 || m == 135.0 || m == -225.0) return -1.0;
    return std::tan(m * kDegToRad);
}

}  // namespace

std::string CalcEngine::format_number(double v) {
    if (!std::isfinite(v)) return "Error";
    v = normalize_zero(v);
    std::ostringstream oss;
    oss.imbue(std::locale::classic());
    oss << std::setprecision(14) << v;
    return oss.str();
}

double CalcEngine::current_number() const {
    if (has_error_) return quiet_nan();
    if (has_exact_current_) return current_value_;
    return parse_c_double(display_);
}

void CalcEngine::set_error(std::string expr_label) {
    display_ = "Error";
    if (!expr_label.empty()) {
        expr_text_ = std::move(expr_label);
    }
    current_value_ = quiet_nan();
    has_exact_current_ = true;
    accumulator_ = 0.0;
    pending_op_.clear();
    last_op_.clear();
    last_operand_ = 0.0;
    replace_on_digit_ = true;
    awaiting_operand_ = false;
    has_error_ = true;
}

void CalcEngine::record_history(std::string text, double value, bool is_error) {
    history_.insert(history_.begin(), CalcHistoryItem{std::move(text), value, is_error});
    if (history_.size() > kMaxHistory) {
        history_.resize(kMaxHistory);
    }
}

void CalcEngine::press_digit(std::string_view d) {
    if (d.size() != 1) return;
    const char ch = d[0];
    if (!((ch >= '0' && ch <= '9') || ch == '.')) return;

    if (has_error_) {
        clear_all();
    }

    if (replace_on_digit_) {
        if (pending_op_.empty()) {
            expr_text_.clear();
        }
        display_ = (ch == '.') ? "0." : std::string(1, ch);
        replace_on_digit_ = false;
        awaiting_operand_ = false;
        has_exact_current_ = false;
        return;
    }

    if (ch == '.') {
        if (display_.find('.') != std::string::npos) return;
        if (display_.size() >= kMaxInputChars) return;
        display_.push_back('.');
    } else {
        if (display_ == "0") {
            display_.assign(1, ch);
        } else if (display_ == "-0") {
            display_ = "-";
            display_.push_back(ch);
        } else {
            if (display_.size() >= kMaxInputChars) return;
            display_.push_back(ch);
        }
    }
    awaiting_operand_ = false;
    has_exact_current_ = false;
}

void CalcEngine::evaluate_binary(double lhs, std::string_view op, double rhs) {
    const double res = compute_binary(lhs, op, rhs);
    const std::string expr_lhs =
        format_number(lhs) + " " + std::string(op) + " " + format_number(rhs);
    const std::string expr_with_eq = expr_lhs + " =";

    if (!std::isfinite(res)) {
        record_history(expr_lhs + " = Error", quiet_nan(), true);
        set_error(expr_with_eq);
        return;
    }

    const double clean = normalize_zero(res);
    const std::string formatted = format_number(clean);
    record_history(expr_lhs + " = " + formatted, clean, false);
    expr_text_ = expr_with_eq;
    display_ = formatted;
    current_value_ = clean;
    has_exact_current_ = true;
    accumulator_ = clean;
    pending_op_.clear();
    replace_on_digit_ = true;
    awaiting_operand_ = false;
    has_error_ = false;
}

void CalcEngine::apply_op(std::string_view raw_op) {
    const std::string op = normalize_op(raw_op);
    if (op.empty() || has_error_) return;

    if (!pending_op_.empty()) {
        if (awaiting_operand_) {
            // Allow changing the operator before entering the second operand.
            pending_op_ = op;
            expr_text_ = format_number(accumulator_) + " " + op;
            return;
        }
        const double rhs = current_number();
        if (!std::isfinite(rhs)) {
            set_error();
            return;
        }
        last_op_ = pending_op_;
        last_operand_ = rhs;
        evaluate_binary(accumulator_, pending_op_, rhs);
        if (has_error_) return;
    } else {
        const double cur = current_number();
        if (!std::isfinite(cur)) {
            set_error();
            return;
        }
        accumulator_ = normalize_zero(cur);
    }

    pending_op_ = op;
    expr_text_ = format_number(accumulator_) + " " + op;
    replace_on_digit_ = true;
    awaiting_operand_ = true;
}

void CalcEngine::evaluate() {
    if (has_error_) return;

    if (!pending_op_.empty()) {
        const double rhs = awaiting_operand_ ? accumulator_ : current_number();
        if (!std::isfinite(rhs)) {
            set_error();
            return;
        }
        const std::string op = pending_op_;
        last_op_ = op;
        last_operand_ = rhs;
        evaluate_binary(accumulator_, op, rhs);
        return;
    }

    if (!last_op_.empty()) {
        const double lhs = current_number();
        if (!std::isfinite(lhs)) {
            set_error();
            return;
        }
        evaluate_binary(lhs, last_op_, last_operand_);
    }
}

void CalcEngine::apply_unary(std::string_view fn) {
    // Mathematical constants start a fresh operand even from Error state.
    if (fn == "π" || fn == "e") {
        if (has_error_) clear_all();
        if (pending_op_.empty()) expr_text_.clear();
        const double val = (fn == "π") ? std::numbers::pi : std::numbers::e;
        display_ = format_number(val);
        current_value_ = val;
        has_exact_current_ = true;
        replace_on_digit_ = true;
        awaiting_operand_ = false;
        return;
    }

    if (has_error_) return;

    if (fn == "±") {
        if (!replace_on_digit_) {
            if (display_ == "0") return;
            if (!display_.empty() && display_.front() == '-') {
                display_.erase(display_.begin());
            } else {
                display_.insert(display_.begin(), '-');
            }
            awaiting_operand_ = false;
            has_exact_current_ = false;
            return;
        }
        const double cur = current_number();
        if (!std::isfinite(cur)) {
            set_error();
            return;
        }
        const double res = normalize_zero(-cur);
        display_ = format_number(res);
        current_value_ = res;
        has_exact_current_ = true;
        awaiting_operand_ = false;
        return;
    }

    const double cur = current_number();
    if (!std::isfinite(cur)) {
        set_error();
        return;
    }

    double res = quiet_nan();
    if (fn == "%") {
        if (pending_op_ == "+" || pending_op_ == "−") {
            res = accumulator_ * (cur / 100.0);
        } else {
            res = cur / 100.0;
        }
    } else if (fn == "√") {
        res = (cur < 0.0) ? quiet_nan() : std::sqrt(cur);
    } else if (fn == "x²") {
        res = cur * cur;
    } else if (fn == "1/x") {
        res = (cur == 0.0) ? quiet_nan() : (1.0 / cur);
    } else if (fn == "sin") {
        res = trig_sin_deg(cur);
    } else if (fn == "cos") {
        res = trig_cos_deg(cur);
    } else if (fn == "tan") {
        res = trig_tan_deg(cur);
    } else if (fn == "ln") {
        res = (cur <= 0.0) ? quiet_nan() : std::log(cur);
    } else if (fn == "log") {
        res = (cur <= 0.0) ? quiet_nan() : std::log10(cur);
    } else {
        return;
    }

    const std::string label =
        (fn == "%") ? (format_number(cur) + "%")
                    : (std::string(fn) + "(" + format_number(cur) + ")");
    if (!std::isfinite(res)) {
        set_error(label);
        return;
    }

    const double clean = normalize_zero(res);
    if (pending_op_.empty()) {
        expr_text_ = label;
    }
    display_ = format_number(clean);
    current_value_ = clean;
    has_exact_current_ = true;
    replace_on_digit_ = true;
    awaiting_operand_ = false;
}

void CalcEngine::clear_all() {
    display_ = "0";
    expr_text_.clear();
    current_value_ = 0.0;
    has_exact_current_ = true;
    accumulator_ = 0.0;
    pending_op_.clear();
    last_op_.clear();
    last_operand_ = 0.0;
    replace_on_digit_ = true;
    awaiting_operand_ = false;
    has_error_ = false;
}

void CalcEngine::backspace() {
    if (has_error_) {
        clear_all();
        return;
    }
    if (replace_on_digit_) {
        display_ = "0";
        current_value_ = 0.0;
        has_exact_current_ = true;
        replace_on_digit_ = true;
        return;
    }
    if (!display_.empty()) {
        display_.pop_back();
    }
    if (display_.empty() || display_ == "-" || display_ == "-0") {
        display_ = "0";
        current_value_ = 0.0;
        has_exact_current_ = true;
        replace_on_digit_ = true;
    } else {
        has_exact_current_ = false;
    }
}

void CalcEngine::memory_clear() {
    memory_val_ = 0.0;
}

void CalcEngine::memory_recall() {
    if (has_error_) clear_all();
    if (pending_op_.empty()) expr_text_.clear();
    display_ = format_number(memory_val_);
    current_value_ = memory_val_;
    has_exact_current_ = true;
    replace_on_digit_ = true;
    awaiting_operand_ = false;
}

bool CalcEngine::memory_add() {
    if (has_error_) return false;
    const double cur = current_number();
    if (!std::isfinite(cur)) return false;
    const double next = memory_val_ + cur;
    if (!std::isfinite(next)) return false;
    memory_val_ = normalize_zero(next);
    return true;
}

bool CalcEngine::memory_subtract() {
    if (has_error_) return false;
    const double cur = current_number();
    if (!std::isfinite(cur)) return false;
    const double next = memory_val_ - cur;
    if (!std::isfinite(next)) return false;
    memory_val_ = normalize_zero(next);
    return true;
}

bool CalcEngine::recall_history(std::size_t index) {
    if (index >= history_.size()) return false;
    const CalcHistoryItem& item = history_[index];
    if (item.is_error || !std::isfinite(item.value)) return false;
    if (has_error_) clear_all();
    if (pending_op_.empty()) expr_text_.clear();
    const double val = normalize_zero(item.value);
    display_ = format_number(val);
    current_value_ = val;
    has_exact_current_ = true;
    replace_on_digit_ = true;
    awaiting_operand_ = false;
    return true;
}

}  // namespace finn::apps
