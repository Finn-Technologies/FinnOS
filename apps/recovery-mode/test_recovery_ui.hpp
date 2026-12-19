#include <QtTest/QTest>
#include <QTemporaryDir>

int main(int argc, char** argv) {
    QTemporaryDir home;
    if (!home.isValid()) return 100;
    qputenv("HOME", home.path().toUtf8());
    qputenv("FINN_SETTINGS_PATH", home.filePath("settings").toUtf8());
    qputenv("SHELL", "/bin/sh");
    qputenv("QT_QPA_PLATFORM", "offscreen");
    FinnApplication app(argc, argv, QStringLiteral("recovery-mode"));
#ifdef __linux__
    {
        LiveXkbKeymapFilter filter;
        QLineEdit edit;
        edit.installEventFilter(&filter);
        auto type = [&](int key, unsigned scan, const QString& text,
                        Qt::KeyboardModifiers mods = {}, QEvent::Type event = QEvent::KeyPress) {
            QKeyEvent input(event, key, mods, scan, 0, 0, text);
            QCoreApplication::sendEvent(&edit, &input);
        };
        // Qt libinput and evdev both deliver XKB scan codes, even on linuxfb.
        if (!filter.setLayout("tr", "")) return 20;
        type(Qt::Key_I, 31, "i");
        type(Qt::Key_Apostrophe, 48, "'");
        type(Qt::Key_BracketLeft, 34, "[");
        type(Qt::Key_Ampersand, 16, "&", Qt::ShiftModifier);
        type(Qt::Key_Alt, 108, "");
        type(Qt::Key_Less, 94, "<", Qt::AltModifier);
        type(Qt::Key_Alt, 108, "", {}, QEvent::KeyRelease);
        if (edit.text() != QStringLiteral("ıiğ/|")) {
            qWarning() << "Turkish Q mapping:" << edit.text();
            return 21;
        }
        if (filter.setLayout("missing_layout", "")) return 22;
        type(Qt::Key_I, 31, "i");
        if (!edit.text().endsWith(QStringLiteral("ı"))) return 23;
        if (!filter.setLayout("de", "")) return 24;
        type(Qt::Key_Y, 29, "y");
        if (!filter.setLayout("us", "")) return 25;
        type(Qt::Key_Y, 29, "y");
        QTest::keyClick(&edit, Qt::Key_Backspace);
        if (edit.text() != QStringLiteral("ıiğ/|ız")) return 26;
    }
#endif
    if (signed_install_cmdline("finn.install") ||
        signed_install_cmdline("finn.secure=live-old") ||
        !signed_install_cmdline("quiet finn.secure=live finn.install")) return 40;
    {
        RecoveryWindow signed_window(true);
        signed_window.resize(1366, 768);
        signed_window.show();
        QTest::qWait(100);
        auto* pages = signed_window.findChild<FinnPageStack*>();
        if (!pages || pages->currentIndex() != RecoveryWindow::PageHub) return 41;
        for (auto* row : pages->currentWidget()->findChildren<OobeOptionRow*>()) {
            if (row->accessibleName() == "Repair Startup" || row->accessibleName() == "Reinstall FinnOS")
                return 42;
        }
        signed_window.openPage("reinstall");
        signed_window.openPage("bootloader");
        if (pages->currentIndex() != RecoveryWindow::PageHub) return 43;
        QTest::keyClick(&signed_window, Qt::Key_Return);
        if (pages->currentIndex() != RecoveryWindow::PageInstallMode) return 44;
        const auto rows = pages->currentWidget()->findChildren<OobeOptionRow*>();
        if (rows.size() != 1 || !rows.first()->isSelected() ||
            rows.first()->accessibleName() != QStringLiteral("Erase disk · Single system")) return 45;
        QTest::keyClick(&signed_window, Qt::Key_Return);
        if (pages->currentIndex() != RecoveryWindow::PageInstallTarget) return 46;
        for (auto* row : pages->currentWidget()->findChildren<OobeToggleRow*>()) {
            if (row->isVisible() || row->toggle()->isChecked()) return 47;
        }
    }
    RecoveryWindow window(false);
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
#ifdef __linux__
    // Go from the hub to the chooser, then to a real PTY without a mouse.
    QTest::keyClick(&window, Qt::Key_K, Qt::ControlModifier | Qt::AltModifier);
    if (stack->currentIndex() != RecoveryWindow::PageKeyboard) return 30;
    auto* search = stack->currentWidget()->findChild<QLineEdit*>();
    if (!search || !search->hasFocus()) return 31;
    QTest::keyClicks(search, "tr");
    QTest::keyClick(search, Qt::Key_Return);
    QKeyEvent physical(QEvent::KeyPress, Qt::Key_I, {}, 31, 0, 0, "i");
    QCoreApplication::sendEvent(search, &physical);
    if (search->text() != QStringLiteral("trı")) return 32;
    QTest::keyClick(search, Qt::Key_Escape);
    if (stack->currentIndex() != RecoveryWindow::PageHub) return 33;
    QTest::keyClick(&window, Qt::Key_T, Qt::ControlModifier | Qt::AltModifier);
    auto* term = window.findChild<FinnTerminalWidget*>();
    if (!term || !term->isVisible() || !term->running()) return 34;
    term->sendText("printf '%s' '");
    const auto type = [term](int key, unsigned scan, const QString& text,
                             Qt::KeyboardModifiers mods = {}) {
        QKeyEvent input(QEvent::KeyPress, key, mods, scan, 0, 0, text);
        QCoreApplication::sendEvent(term, &input);
    };
    type(Qt::Key_I, 31, "i");
    type(Qt::Key_Ampersand, 16, "&", Qt::ShiftModifier);
    type(Qt::Key_Less, 94, "<", Qt::GroupSwitchModifier);
    term->sendText("' > result\n");
    if (!QTest::qWaitFor([&] {
        QFile file(home.filePath("result"));
        return file.open(QIODevice::ReadOnly) && file.readAll() == QStringLiteral("ı/|").toUtf8();
    }, 4000)) return 35;
    QTest::keyClick(term, Qt::Key_T, Qt::ControlModifier | Qt::AltModifier);
    if (term->isVisible()) return 36;
    int exit_code = -1;
    const auto connection = QObject::connect(term, &FinnTerminalWidget::shellExited, &window,
                                             [&](int code) { exit_code = code; });
    term->sendText("exit 17\n");
    if (!QTest::qWaitFor([&] { return exit_code == 17; }, 3000)) return 37;
    QObject::disconnect(connection);
    if (!QTest::qWaitFor([&] { return term->running(); }, 3000)) return 38;
#endif
    return 0;
}
