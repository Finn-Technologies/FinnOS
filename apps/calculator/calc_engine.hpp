// Pure C++20 zero-Qt calculator state machine and math engine for finn-calculator.

#ifndef FINN_APPS_CALC_ENGINE_HPP
#define FINN_APPS_CALC_ENGINE_HPP

#include <cstddef>
#include <string>
#include <string_view>
#include <vector>

namespace finn::apps {

struct CalcHistoryItem {
    std::string text;
    double value = 0.0;
    bool is_error = false;
};

class CalcEngine {
public:
    static constexpr std::size_t kMaxHistory = 30;
    static constexpr std::size_t kMaxInputChars = 32;

    static std::string format_number(double v);

    const std::string& display() const { return display_; }
    const std::string& expr_text() const { return expr_text_; }
    double memory_value() const { return memory_val_; }
    std::string memory_text() const { return format_number(memory_val_); }
    bool has_memory() const { return memory_val_ != 0.0; }
    bool has_error() const { return has_error_; }
    const std::vector<CalcHistoryItem>& history() const { return history_; }

    void press_digit(std::string_view d);
    void apply_op(std::string_view op);
    void apply_unary(std::string_view fn);
    void evaluate();
    void clear_all();
    void backspace();

    void memory_clear();
    void memory_recall();
    bool memory_add();
    bool memory_subtract();
    bool recall_history(std::size_t index);

private:
    double current_number() const;
    void set_error(std::string expr_label = {});
    void record_history(std::string text, double value, bool is_error);
    void evaluate_binary(double lhs, std::string_view op, double rhs);

    std::string display_ = "0";
    std::string expr_text_;
    double current_value_ = 0.0;
    bool has_exact_current_ = true;
    double accumulator_ = 0.0;
    std::string pending_op_;
    std::string last_op_;
    double last_operand_ = 0.0;
    bool replace_on_digit_ = true;
    bool awaiting_operand_ = false;
    bool has_error_ = false;
    double memory_val_ = 0.0;
    std::vector<CalcHistoryItem> history_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_CALC_ENGINE_HPP
