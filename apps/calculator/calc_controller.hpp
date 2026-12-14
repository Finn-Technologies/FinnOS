// Thin Qt 6 QObject bridge exposing CalcEngine to CalculatorApp.qml.

#ifndef FINN_APPS_CALC_CONTROLLER_HPP
#define FINN_APPS_CALC_CONTROLLER_HPP

#include "calc_engine.hpp"

#include <QObject>
#include <QString>
#include <QStringList>

namespace finn::apps {

class CalcController : public QObject {
    Q_OBJECT

    Q_PROPERTY(QString display READ display NOTIFY stateChanged)
    Q_PROPERTY(QString exprText READ exprText NOTIFY stateChanged)
    Q_PROPERTY(QString memoryText READ memoryText NOTIFY stateChanged)
    Q_PROPERTY(bool hasMemory READ hasMemory NOTIFY stateChanged)
    Q_PROPERTY(bool hasError READ hasError NOTIFY stateChanged)
    Q_PROPERTY(QStringList historyList READ historyList NOTIFY stateChanged)

public:
    explicit CalcController(QObject* parent = nullptr);

    QString display() const;
    QString exprText() const;
    QString memoryText() const;
    bool hasMemory() const { return engine_.has_memory(); }
    bool hasError() const { return engine_.has_error(); }
    QStringList historyList() const;

    Q_INVOKABLE void pressDigit(const QString& d);
    Q_INVOKABLE void applyOp(const QString& op);
    Q_INVOKABLE void applyUnary(const QString& fn);
    Q_INVOKABLE void evaluate();
    Q_INVOKABLE void clearAll();
    Q_INVOKABLE void backspace();

    Q_INVOKABLE void memoryClear();
    Q_INVOKABLE void memoryRecall();
    Q_INVOKABLE bool memoryAdd();
    Q_INVOKABLE bool memorySubtract();
    Q_INVOKABLE bool recallHistory(int index);

signals:
    void stateChanged();

private:
    CalcEngine engine_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_CALC_CONTROLLER_HPP
