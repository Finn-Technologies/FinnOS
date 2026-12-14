// Thin Qt 6 QObject bridge implementation for finn-calculator.

#include "calc_controller.hpp"

#include <QByteArray>

namespace finn::apps {

namespace {

QString to_qstring(std::string_view sv) {
    return QString::fromUtf8(sv.data(), static_cast<qsizetype>(sv.size()));
}

}  // namespace

CalcController::CalcController(QObject* parent) : QObject(parent) {}

QString CalcController::display() const {
    return to_qstring(engine_.display());
}

QString CalcController::exprText() const {
    return to_qstring(engine_.expr_text());
}

QString CalcController::memoryText() const {
    return to_qstring(engine_.memory_text());
}

QStringList CalcController::historyList() const {
    QStringList list;
    list.reserve(static_cast<qsizetype>(engine_.history().size()));
    for (const CalcHistoryItem& item : engine_.history()) {
        list.append(to_qstring(item.text));
    }
    return list;
}

void CalcController::pressDigit(const QString& d) {
    const QByteArray utf8 = d.toUtf8();
    engine_.press_digit(std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    emit stateChanged();
}

void CalcController::applyOp(const QString& op) {
    const QByteArray utf8 = op.toUtf8();
    engine_.apply_op(std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    emit stateChanged();
}

void CalcController::applyUnary(const QString& fn) {
    const QByteArray utf8 = fn.toUtf8();
    engine_.apply_unary(std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    emit stateChanged();
}

void CalcController::evaluate() {
    engine_.evaluate();
    emit stateChanged();
}

void CalcController::clearAll() {
    engine_.clear_all();
    emit stateChanged();
}

void CalcController::backspace() {
    engine_.backspace();
    emit stateChanged();
}

void CalcController::memoryClear() {
    engine_.memory_clear();
    emit stateChanged();
}

void CalcController::memoryRecall() {
    engine_.memory_recall();
    emit stateChanged();
}

bool CalcController::memoryAdd() {
    const bool ok = engine_.memory_add();
    if (ok) emit stateChanged();
    return ok;
}

bool CalcController::memorySubtract() {
    const bool ok = engine_.memory_subtract();
    if (ok) emit stateChanged();
    return ok;
}

bool CalcController::recallHistory(int index) {
    if (index < 0) return false;
    const bool ok = engine_.recall_history(static_cast<std::size_t>(index));
    if (ok) emit stateChanged();
    return ok;
}

}  // namespace finn::apps
