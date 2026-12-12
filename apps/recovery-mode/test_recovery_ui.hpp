#include <QtTest/QTest>

int main(int argc, char** argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    FinnApplication app(argc, argv, QStringLiteral("recovery-mode"));
    RecoveryWindow window;
    window.resize(1280, 832);
    window.show();
    FinnPointerOverlay pointer(&window);
    pointer.show();
    QTest::qWait(50);
    auto* stack = window.findChild<FinnPageStack*>();
    if (!stack || stack->currentIndex() != RecoveryWindow::PageHub) return 1;

    OobeCircleNavButton* next = nullptr;
    for (auto* button : window.findChildren<OobeCircleNavButton*>()) {
        if (button->accessibleName() == QStringLiteral("Next")) next = button;
    }
    if (!next || !next->isVisible()) return 2;
    const auto at = next->mapTo(&window, next->rect().center());
    QTest::mouseMove(window.windowHandle(), at);
    QTest::qWait(600);
    const auto& theme = FinnThemeManager::instance().tokens();
    const auto frame = finn::comp::build_pointer_frame(finn::comp::PointerShape::Pointer);
    const double scale = theme.cursor_size / finn::comp::kPointerCanonicalSize;
    if (pointer.pos() != at - QPoint(qRound(frame.hot_x * scale), qRound(frame.hot_y * scale))) return 3;
    if (pointer.grab().toImage() != finn::comp::render_pointer_shape_image(
            finn::comp::PointerShape::Pointer, theme.cursor_size, theme.dark)) return 4;

    QTest::mouseClick(window.windowHandle(), Qt::LeftButton, Qt::NoModifier, at);
    if (stack->currentIndex() != RecoveryWindow::PageInstallMode) return 5;
    QTest::keyClick(&window, Qt::Key_Escape);
    QTest::qWait(250);
    if (stack->currentIndex() != RecoveryWindow::PageHub || stack->currentWidget()->pos() != QPoint()) return 6;
    QTest::keyClick(&window, Qt::Key_Return);
    if (stack->currentIndex() != RecoveryWindow::PageInstallMode) return 7;
    QTest::keyClick(&window, Qt::Key_Escape);
    QTest::qWait(250);
    auto* hub = stack->currentWidget();
    const auto choices = hub->findChildren<OobeOptionRow*>();
    const QStringList expected{"Install FinnOS", "Reinstall FinnOS", "Disk Utility",
                               "Repair Startup", "System Logs", "Terminal", "Network",
                               "Keyboard", "Restart", "Shut Down"};
    QStringList names;
    for (auto* choice : choices) names.append(choice->accessibleName());
    if (names != expected) return 8;
    auto* logs = choices.at(4);
    QTest::mouseClick(logs, Qt::LeftButton);
    if (!logs->isSelected() || choices.first()->isSelected()) return 9;
    QTest::keyClick(&window, Qt::Key_Return);
    if (stack->currentIndex() != RecoveryWindow::PageLogs) return 10;
    auto* output = stack->currentWidget()->findChild<QPlainTextEdit*>();
    if (!output || !QTest::qWaitFor([output] {
            return output->toPlainText().contains(QStringLiteral("Firmware:"));
        }, 4000)) return 11;
    QTest::keyClick(&window, Qt::Key_Escape);
    window.resize(800, 600);
    if (window.size() != QSize(800, 600)) return 15;
    QTest::qWait(250);
    for (int i : {6, 7}) {
        QTest::mouseClick(choices.at(i), Qt::LeftButton);
        QTest::keyClick(&window, Qt::Key_Return);
        if (stack->currentIndex() != (i == 6 ? RecoveryWindow::PageNetwork
                                            : RecoveryWindow::PageKeyboard)) return 12;
        QTest::keyClick(&window, Qt::Key_Escape);
        if (stack->currentIndex() != RecoveryWindow::PageHub) return 13;
    }
    QTest::qWait(250);
    for (auto* choice : choices) {
        const auto center = choice->mapTo(&window, choice->rect().center());
        if (window.childAt(center) != choice) return 14;
    }
    return 0;
}
