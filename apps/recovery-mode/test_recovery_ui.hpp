#include <QtTest/QTest>
#include <QApplication>
#include <QTemporaryDir>
#include <cstdio>

static bool checkNextContrast() {
    OobeCircleNavButton next(false, true);
    next.show();
    auto arrowVisible = [&]() {
        const QImage image = next.grab().toImage();
        const auto sample = [&](int x, int y) {
            return qGray(image.pixel(qRound(x * image.devicePixelRatio()), qRound(y * image.devicePixelRatio())));
        };
        const int background = sample(14, 28);
        for (int y = 18; y < 39; ++y)
            for (int x = 21; x < 36; ++x)
                if (std::abs(sample(x, y) - background) >= 90) return true;
        return false;
    };
    QEnterEvent entered({28, 28}, {28, 28}, {28, 28});
    QCoreApplication::sendEvent(&next, &entered);
    QTest::qWait(350);
    if (!arrowVisible()) return false;
    QTest::mousePress(&next, Qt::LeftButton);
    QTest::qWait(300);
    const bool visible = arrowVisible();
    QTest::mouseRelease(&next, Qt::LeftButton);
    return visible;
}

static int checkGermanRecovery(const QTemporaryDir& bin) {
    const QLocale en("en_US"), de("de_AT");
    if (!german_recovery({}, {}, de) || german_recovery({}, "quiet finn.recovery.lang=de-old", en) ||
        !german_recovery({}, "finn.recovery.lang=en\tfinn.recovery.lang=de quiet", en) ||
        german_recovery({}, "finn.recovery.lang=en", de) ||
        !german_recovery("de", "finn.recovery.lang=en", en) ||
        german_recovery("en", "finn.recovery.lang=de", de)) return 101;
    RecoveryTranslations translator;
    if (!translator.installGerman() || translator.keyboards.isEmpty()) return 102;
    if (install_step_text("REPAIR BOOTLOADER") != "Bootloader reparieren" ||
        install_step_text("REINSTALL (PRESERVING USER DATA ON /dev/testa1)") !=
            "Neu installieren und Benutzerdaten auf /dev/testa1 erhalten" ||
        install_step_text("OTHER /dev/testa1") != "OTHER /dev/testa1") return 113;
    RecoveryWindow window(false, bin.filePath("test-progress"));
    window.resize(1280, 800);
    window.show();
    QTest::qWait(80);
    auto* pages = window.findChild<FinnPageStack*>();
    if (!pages || window.accessibleName() != QStringLiteral("FinnOS-Wiederherstellungsmodus")) return 103;
    auto rows = [&] { return pages->currentWidget()->findChildren<OobeOptionRow*>(); };
    if (rows().isEmpty() || rows().first()->accessibleName() != "FinnOS installieren" ||
        !rows().first()->accessibleDescription().contains("System installieren")) return 104;
    QTest::keyClick(&window, Qt::Key_Return);
    if (rows().size() != 3 || rows().at(1)->accessibleName() != "Mehrere Systeme") return 105;
    window.openPage("drive");
    QTest::qWait(80);
    const auto disks = rows();
    if (disks.size() != 3 || !disks[0]->accessibleName().contains("/dev/testa") ||
        disks[1]->isEnabled() || !disks[1]->accessibleName().contains("Live-Medium") ||
        disks[2]->isEnabled() || !disks[2]->accessibleName().contains(QStringLiteral("Schreibgeschützt")))
        return 106;
    window.resize(854, 480);
    window.openPage("review");
    QTest::qWait(80);
    auto* review = pages->currentWidget()->findChild<QScrollArea*>();
    auto* confirm = pages->currentWidget()->findChild<OobeToggleRow*>();
    if (!review || !confirm || confirm->toggle()->isChecked() ||
        confirm->toggle()->accessibleName() != QStringLiteral("/dev/testa löschen")) return 108;
    auto* warning = review->widget()->findChild<QLabel*>(QString{}, Qt::FindDirectChildrenOnly);
    if (!warning || !warning->text().contains(QStringLiteral("Auf /dev/testa werden alle Partitionen")) ||
        warning->text().contains("%1") || warning->height() < warning->heightForWidth(warning->width())) return 109;
    auto* bar = review->verticalScrollBar();
    if (bar->maximum() <= 0 || bar->value() != 0) return 110;
    QTest::keyClick(review, Qt::Key_PageDown);
    if (bar->value() == 0 || confirm->toggle()->isChecked()) return 111;
    window.openPage("review");
    QTest::qWait(80);
    if (bar->value() != 0) return 112;
    window.resize(1280, 800);
    window.openPage("disks");
    QTest::qWait(80);
    bool canceled = false;
    for (auto* link : pages->currentWidget()->findChildren<QuietLink*>()) {
        if (link->accessibleName() != QStringLiteral("Löschen")) continue;
        QTimer::singleShot(0, &window, [&] {
            if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget())) {
                auto* cancel = box->button(QMessageBox::Cancel);
                canceled = cancel && cancel == box->defaultButton() && cancel->text() == "Abbrechen" &&
                    box->text().contains("/dev/testa1") && box->text().contains("Daten");
                box->reject();
            }
        });
        link->click();
        break;
    }
    if (!canceled || QFileInfo::exists(bin.filePath("called")) ||
        QFileInfo::exists(bin.filePath("unrelated"))) return 107;
    window.openPage("review");
    QTest::qWait(80);
    confirm = pages->currentWidget()->findChild<OobeToggleRow*>();
    OobeCircleNavButton* next = nullptr;
    for (auto* button : window.findChildren<OobeCircleNavButton*>())
        if (button->isVisible() && button->accessibleName() == "Weiter") next = button;
    if (!confirm || !next || next->isEnabled() || confirm->toggle()->isChecked()) return 114;
    confirm->toggle()->click();
    next->click();
    if (pages->currentIndex() != RecoveryWindow::PageInstallProgress) return 115;
    auto* log = pages->currentWidget()->findChild<QPlainTextEdit*>();
    if (!log || !QTest::qWaitFor([&] {
            for (auto* label : pages->currentWidget()->findChildren<QLabel*>())
                if (label->text() == "Chroot und Bootloader einrichten") return true;
            return false;
        }, 2500)) return 116;
    QFile resume(bin.filePath("test-progress.resume"));
    if (!resume.open(QIODevice::WriteOnly)) return 117;
    if (!QTest::qWaitFor([&] { return log->isVisible(); }, 2500)) return 118;
    const auto raw = log->toPlainText();
    if (!raw.contains("--disk /dev/testa") || !raw.contains("--mode clean") ||
        raw.contains("--language") || raw.contains("--keyboard") ||
        !raw.contains("===== [7/8] CHROOT & BOOTLOADER =====") ||
        !raw.contains(QStringLiteral("den Abschluss nicht bestätigt"))) return 119;
    const WorldKeyboardLayout custom{"de", "private", "de", "DE-PRIVATE", "Private variant"};
    if (keyboard_name(custom) != custom.display_name) return 120;
#ifdef __linux__
    QTest::keyClick(&window, Qt::Key_Escape);
    window.openPage("keyboard");
    auto* search = pages->currentWidget()->findChild<QLineEdit*>();
    if (!search) return 121;
    auto choose = [&](const QString& query, const QString& expected) {
        search->setText(query);
        QTest::keyClick(search, Qt::Key_Return);
        QTest::qWait(40);
        for (const auto* row : rows())
            if (row->isSelected() && row->accessibleName() == expected) return true;
        return false;
    };
    // "Deutsch" also matches the Austrian and Swiss layouts.
    if (!choose("Deutsch", "Deutsch")) return 122;
    QKeyEvent physical(QEvent::KeyPress, Qt::Key_Y, {}, 29, 0, 0, "y");
    QCoreApplication::sendEvent(search, &physical);
    if (search->text() != "Deutschz") return 123;
    if (!choose("tr", QStringLiteral("Türkisch Q (Türkçe)")) ||
        !choose("German", "Deutsch") || !choose("us-intl", "Englisch (USA, international)")) return 124;
#endif
    return 0;
}

// Only synthetic disks and stub tools are visible to these windows. Never run a disk helper on the host.
static int checkDiskChoices() {
    QTemporaryDir bin;
    if (!bin.isValid()) return 50;
    auto tool = [&](const QString& name, const QByteArray& body) {
        QFile file(bin.filePath(name));
        return file.open(QIODevice::WriteOnly) && file.write("#!/bin/sh\n" + body) > 0 &&
            file.setPermissions(QFileDevice::ReadOwner | QFileDevice::WriteOwner | QFileDevice::ExeOwner);
    };
    const auto marker = bin.filePath("called");
    const auto unrelated = bin.filePath("unrelated");
    if (!tool("test-progress", R"(echo "$@"
echo '===== [7/8] CHROOT & BOOTLOADER ====='
echo '===== [8/0] INVALID ====='
i=0
while [ ! -f "$0.resume" ] && [ "$i" -lt 100 ]; do
    /bin/sleep 0.05
    i=$((i + 1))
done
exit 0
)")) return 51;
    if (!tool("bash", "echo called >> \"" + marker.toUtf8() + "\"\nexit 1\n")) return 51;
    for (const auto* name : {"sgdisk", "mkfs.ext4", "swapoff", "umount", "partprobe", "bootctl"}) {
        if (!tool(name, "echo called >> \"" + unrelated.toUtf8() + "\"\nexit 1\n")) return 51;
    }
    const QByteArray layout = R"(printf '%s\n' '{"blockdevices":[
        {"name":"testa","type":"disk","model":"Same","size":51539607552,"pttype":"gpt",
         "children":[{"name":"testa1","type":"part","fstype":"ext4","start":2048,
                      "partuuid":"f4d71c7a-cdf8-4374-b649-6dc89a783b05","size":4294967296}]},
        {"name":"testb","type":"disk","model":"Same","size":2147483648,
         "children":[{"name":"testb1","type":"part","mountpoint":"/run/archiso/bootmnt"}]},
        {"name":"testc","type":"disk","ro":true,"model":"Same","size":2147483648,
         "children":[{"name":"testc1","type":"part","fstype":"ext4"}]}]}'
)";
    if (!tool("lsblk", layout)) return 52;
    if (!tool("parted", R"([ "$1" = -ms ] || exit 1
printf '%s\n' '1:5368709120B:9126805503B:3758096384B:free;' '1:16106127360B:17179869183B:1073741824B:free;'
)")) return 52;
    const auto path = qgetenv("PATH");
    qputenv("PATH", bin.path().toUtf8());
    if (int error = checkGermanRecovery(bin)) return error;
    RecoveryWindow window(false, bin.filePath("fake-installer"));
    window.resize(1280, 800);
    window.show();
    window.openPage("disks");
    QTest::qWait(80);
    auto* pages = window.findChild<FinnPageStack*>();
    if (!pages || pages->currentIndex() != RecoveryWindow::PageDiskUtility) return 53;
    auto findAction = [&](const QString& action) -> QuietLink* {
        for (auto* link : pages->currentWidget()->findChildren<QuietLink*>())
            if (link->accessibleName() == action) return link;
        return nullptr;
    };
    for (const auto* action : {"New GPT", "New MBR", "Delete", "Format", "Create & Format", "+512M EFI"}) {
        if (QString::fromLatin1(action) == "Create & Format") {
            auto* create = findAction("New");
            if (!create) return 54;
            create->click();
            auto* size = pages->currentWidget()->findChild<QSlider*>();
            if (!size || size->maximum() != 4 || size->value() != 4) return 85;
            size->setValue(3);
            auto* fs = findAction("FS: ext4");
            if (!fs) return 86;
            fs->click();
            if (size->value() != 3) return 87;
        }
        auto* button = findAction(QString::fromLatin1(action));
        if (!button || !button->isEnabled() || !button->isVisible()) return 54;
        bool prompted = false;
        QTimer::singleShot(0, &window, [&] {
            if (auto* dialog = qobject_cast<QMessageBox*>(QApplication::activeModalWidget())) {
                for (auto* label : dialog->findChildren<QLabel*>())
                    prompted |= label->text().contains(QStringLiteral("/dev/testa"));
                prompted &= dialog->defaultButton() == dialog->button(QMessageBox::Cancel);
                if (QString::fromLatin1(action) == "Create & Format")
                    prompted &= dialog->text().contains("3072 MiB btrfs");
                if (QString::fromLatin1(action) == "Delete") dialog->button(QMessageBox::Cancel)->click();
                else QTest::keyClick(dialog, Qt::Key_Escape);
            }
        });
        button->click();
        QTest::qWait(40);
        if (!prompted || QFileInfo::exists(marker) || QFileInfo::exists(unrelated)) {
            std::fprintf(stderr, "%s prompt=%d helper=%d\n", action, prompted, QFileInfo::exists(marker));
            return 55;
        }
    }
    // An explicit confirmation can reach the stub, which fails. Controls must recover afterward.
    auto* format = findAction("Format");
    QTimer::singleShot(0, &window, [] {
        if (auto* dialog = qobject_cast<QMessageBox*>(QApplication::activeModalWidget())) {
            for (auto* button : dialog->buttons()) {
                if (dialog->buttonRole(button) == QMessageBox::DestructiveRole) {
                    button->click();
                    return;
                }
            }
            dialog->reject();
        }
    });
    format->click();
    if (format->isEnabled() || !QTest::qWaitFor([&] {
            return QFileInfo::exists(marker) && format->isEnabled();
        }, 3000)) return 62;
    if (QFileInfo::exists(unrelated)) return 63;
    window.openPage("drive");
    QTest::qWait(60);
    const auto rows = pages->currentWidget()->findChildren<OobeOptionRow*>();
    if (rows.size() != 3 || !rows[0]->isSelected() || !rows[0]->isEnabled() ||
        !rows[0]->accessibleName().contains("/dev/testa") || !rows[0]->accessibleName().contains("48") ||
        rows[1]->isEnabled() || !rows[1]->accessibleName().contains("Live media") ||
        rows[2]->isEnabled() || !rows[2]->accessibleName().contains("Read-only")) return 56;
    window.openPage("reinstall");
    QTest::qWait(60);
    const auto partitions = pages->currentWidget()->findChildren<OobeOptionRow*>();
    if (partitions.size() != 1 || !partitions.first()->accessibleName().contains("/dev/testa1")) return 57;
    window.openPage("bootloader");
    QTest::keyClick(&window, Qt::Key_Return);
    QTest::qWait(60);
    if (pages->currentIndex() != RecoveryWindow::PageInstallTarget) return 64;
    auto candidates = pages->currentWidget()->findChildren<OobeOptionRow*>();
    if (candidates.size() != 1 || candidates[0]->isSelected()) return 65;
    QTest::keyClick(&window, Qt::Key_Return);
    if (pages->currentIndex() != RecoveryWindow::PageInstallTarget) return 66;
    QTest::mouseClick(candidates[0], Qt::LeftButton);
    QTest::keyClick(&window, Qt::Key_Return);
    QTest::qWait(80);
    if (pages->currentIndex() != RecoveryWindow::PageInstallReview) return 67;
    const auto toggles = pages->currentWidget()->findChildren<OobeToggleRow*>();
    if (toggles.size() != 1 || toggles[0]->toggle()->isChecked()) return 68;
    QTest::keyClick(&window, Qt::Key_Return);
    if (pages->currentIndex() != RecoveryWindow::PageInstallReview) return 69;
    QTest::keyClick(&window, Qt::Key_Escape);
    QTest::keyClick(&window, Qt::Key_Escape);
    if (pages->currentIndex() != RecoveryWindow::PageBootRepair) return 70;
    const auto boot_rows = pages->currentWidget()->findChildren<OobeOptionRow*>();
    if (boot_rows.size() < 2) return 71;
    QTest::mouseClick(boot_rows[1], Qt::LeftButton);
    QTest::keyClick(&window, Qt::Key_Return);
    QTest::qWait(60);
    if (pages->currentIndex() != RecoveryWindow::PageBootRepair || QFileInfo::exists(unrelated)) return 72;
    auto selectRepair = [&]() -> OobeCircleNavButton* {
        window.openPage("bootloader");
        QTest::mouseClick(boot_rows[0], Qt::LeftButton);
        QTest::keyClick(&window, Qt::Key_Return);
        QTest::qWait(60);
        const auto roots = pages->currentWidget()->findChildren<OobeOptionRow*>();
        if (roots.size() != 1 || roots.first()->isSelected()) return nullptr;
        QTest::mouseClick(roots.first(), Qt::LeftButton);
        QTest::keyClick(&window, Qt::Key_Return);
        QTest::qWait(60);
        const auto confirm = pages->currentWidget()->findChildren<OobeToggleRow*>();
        if (confirm.size() != 1 || confirm.first()->toggle()->isChecked()) return nullptr;
        confirm.first()->toggle()->click();
        for (auto* button : window.findChildren<OobeCircleNavButton*>()) {
            if (button->accessibleName() == "Next" && button->isVisible() && button->isEnabled()) return button;
        }
        return nullptr;
    };
    for (const bool missing : {true, false}) {
        if (!missing && !tool("fake-installer", R"(printf 'err'
/bin/sleep 0.15
printf 'or: Cannot open root\nFINN_INSTALL_FAILED'
exit 7
)")) return 73;
        auto* next = selectRepair();
        if (!next) return 74;
        next->click();
        if (!missing) QTest::keyClick(&window, Qt::Key_Escape);
        if (pages->currentIndex() != RecoveryWindow::PageInstallProgress) return 75;
        auto* log = pages->currentWidget()->findChild<QPlainTextEdit*>();
        if (!log || !QTest::qWaitFor([&] { return log->isVisible(); }, 3000)) return 76;
        if (!log->toPlainText().contains(missing ? "Could not start" : "FINN_INSTALL_FAILED")) return 77;
        if (!missing) {
            bool found = false;
            for (auto* label : pages->currentWidget()->findChildren<QLabel*>())
                if (label->isVisible() && label->text() == "Cannot open root") found = true;
            if (!found) return 78;
        }
        QTest::keyClick(&window, Qt::Key_Escape);
        if (pages->currentIndex() != RecoveryWindow::PageHub) return 79;
    }
    for (const auto* marker : {"", "FINN_INSTALL_COMPLETE", "FINN_BOOT_REPAIR_COMPLETE"}) {
        if (!tool("fake-installer", QByteArray("echo ") + marker + "\nexit 0\n")) return 88;
        auto* next = selectRepair();
        if (!next) return 89;
        next->click();
        if (QString::fromLatin1(marker) == "FINN_BOOT_REPAIR_COMPLETE") {
            if (!QTest::qWaitFor([&] { return pages->currentIndex() == RecoveryWindow::PageComplete; }, 2000))
                return 90;
        } else {
            auto* log = pages->widget(RecoveryWindow::PageInstallProgress)->findChild<QPlainTextEdit*>();
            if (!log || !QTest::qWaitFor([&] {
                    return log->isVisible() && log->toPlainText().contains("without confirming completion");
                }, 2000)) return 91;
        }
        QTest::keyClick(&window, Qt::Key_Escape);
    }
    auto* reviewed = selectRepair();
    if (!reviewed || !tool("fake-installer", "echo started > \"" + unrelated.toUtf8() + "\"\n")) return 80;
    if (!tool("lsblk", QByteArray(layout).replace("f4d71c7a", "ad1b9a4e"))) return 81;
    reviewed->click();
    if (reviewed->isEnabled() || pages->currentIndex() != RecoveryWindow::PageInstallReview) return 82;
    QTest::keyClick(&window, Qt::Key_Escape);
    QTest::qWait(60);
    const auto replacement = pages->currentWidget()->findChildren<OobeOptionRow*>();
    if (replacement.size() != 1 || replacement.first()->isSelected() || QFileInfo::exists(unrelated)) return 83;
    if (!tool("lsblk", R"(printf '%s\n' '{"blockdevices":[{"name":"testc","type":"disk","ro":true}]}'
)")) return 58;
    RecoveryWindow blocked(true);
    blocked.show();
    blocked.openPage("drive");
    QTest::qWait(60);
    auto* blocked_pages = blocked.findChild<FinnPageStack*>();
    if (!blocked_pages || blocked_pages->currentIndex() != RecoveryWindow::PageInstallTarget) return 59;
    QTest::keyClick(&blocked, Qt::Key_Return);
    if (blocked_pages->currentIndex() != RecoveryWindow::PageInstallTarget) return 60;
    blocked.openPage("disks");
    for (auto* button : blocked_pages->currentWidget()->findChildren<QuietLink*>()) {
        if (button->isVisible() && button->accessibleName() != "Refresh" && button->isEnabled()) return 61;
    }
    qputenv("PATH", path);
    return 0;
}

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
    if (int error = checkDiskChoices()) return error;
    if (!checkNextContrast()) return 84;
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
    const auto& theme = FinnThemeManager::instance().tokens();
    const auto frame = finn::comp::build_pointer_frame(finn::comp::PointerShape::Pointer);
    const double scale = theme.cursor_size / finn::comp::kPointerCanonicalSize;
    const auto expected_pointer = finn::comp::render_pointer_shape_image(
        finn::comp::PointerShape::Pointer, theme.cursor_size, theme.dark);
    if (!QTest::qWaitFor([&] { return pointer.grab().toImage() == expected_pointer; }, 2000)) return 4;
    if (pointer.pos() != at - QPoint(qRound(frame.hot_x * scale), qRound(frame.hot_y * scale))) return 3;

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
