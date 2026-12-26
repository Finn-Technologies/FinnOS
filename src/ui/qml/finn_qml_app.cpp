#include "ui/qml/finn_qml_app.hpp"
#include "ui/qml/finn_qml_types.hpp"

#include "ui/finn/tokens.hpp"
#include "system/sys_files.hpp"
#include "common/paths.hpp"

#include <QDir>
#include <QFile>
#include <QFileSystemWatcher>
#include <QHash>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocale>
#include <QProcessEnvironment>
#include <QTranslator>
#include <QFileInfo>
#include <QFont>
#include <QFontDatabase>
#include <QImage>
#include <QQmlContext>
#ifdef QT_QUICKCONTROLS2_LIB
#include <QQuickStyle>
#endif
#include <QQuickWindow>
#include <QTimer>
#include <QProcess>
#include <QShortcut>
#include <QTemporaryFile>
#include <QInputMethod>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace finn::ui::qml {

bool AssistantBridge::available() const {
    return QFileInfo(QString::fromLatin1(finn::kDeepSystemBinary)).isExecutable();
}

namespace {

bool launchDeepSystem(QStringList args, const QString& draft,
                      const QString& instruction = {}) {
    QProcess process;
    process.setProgram(QString::fromLatin1(finn::kDeepSystemBinary));
    // Keep selections out of process listings. The detached child inherits
    // an open read descriptor, so the private temporary name can disappear.
    QTemporaryFile input;
    if (!draft.isEmpty()) {
        auto bytes = draft.left(7600).toUtf8();
        if (!input.open() || input.write(bytes) != bytes.size() || !input.flush()) return false;
        process.setStandardInputFile(input.fileName());
        args << "--draft-stdin";
    }
    if (!instruction.isEmpty()) {
        auto env = QProcessEnvironment::systemEnvironment();
        env.insert(QStringLiteral("FINN_DEEPSYSTEM_INSTRUCTION"), instruction.left(600));
        process.setProcessEnvironment(env);
    }
    process.setArguments(args);
    return process.startDetached();
}

}  // namespace

AssistantBridge::AssistantBridge(QObject* parent)
    : QObject(parent) {}

void AssistantBridge::captureBackdrop(QObject* window) {
    auto* win = qobject_cast<QQuickWindow*>(window);
    if (win) finn::ui::qml::capture_window_backdrop(win);
}

QString AssistantBridge::backdropFor(double x, double y, double w, double h,
                                     const QString& tailSide, double tailX, double tailY,
                                     double radius, double blur) {
    return finn::ui::qml::render_backdrop_image(x, y, w, h, tailSide, tailX, tailY, radius, blur);
}

bool AssistantBridge::open(const QString& page, const QString& draft) {
    static const QStringList pages{"chat", "models", "providers", "profile"};
    if (!pages.contains(page) || !available()) return false;
    return launchDeepSystem({"--open", page}, draft);
}

bool AssistantBridge::openAction(const QString& action, const QString& draft) {
    static const QStringList actions{"proofread", "rewrite", "friendly", "professional",
                                     "concise", "shorten", "summary", "summarize", "keypoints",
                                     "table", "list", "translate"};
    if (!actions.contains(action) || draft.trimmed().isEmpty() || !available()) return false;
    return launchDeepSystem({"--open", "chat", "--action", action}, draft);
}

bool AssistantBridge::openChange(const QString& instruction, const QString& draft) {
    const QString body = instruction.trimmed();
    if (body.isEmpty() || draft.trimmed().isEmpty() || !available()) return false;
    return launchDeepSystem({"--open", "chat", "--action", "custom"}, draft, body);
}

int AssistantBridge::quickAction(const QString& action, const QString& text,
                                 const QString& question) {
    const int id = ++next_quick_id_;
    // Fail asynchronously so QML has already stored the returned request id.
    auto fail = [this, id](const QString& message) {
        QTimer::singleShot(0, this, [this, id, message] { emit quickFailed(id, message); });
    };
    const QString key = action.trimmed().toLower();
    const QString body = text.trimmed();
    const QString extra = question.trimmed();
    if (body.isEmpty() || body.size() > 8000 || ((key == "ask" || key == "custom") && extra.isEmpty())) {
        fail(tr("Select up to 8,000 characters and enter a request."));
        return id;
    }
    auto* process = new QProcess(this);
    auto env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("FINN_DEEPSYSTEM_INSTRUCTION"), extra.left(600));
    process->setProcessEnvironment(env);
    connect(process, &QProcess::errorOccurred, this, [this, process, id](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            process->deleteLater();
            emit quickFailed(id, tr("DeepSystem unavailable"));
        }
    });
    connect(process, &QProcess::finished, this, [this, process, id](int code, QProcess::ExitStatus status) {
        const auto answer = QString::fromUtf8(process->readAllStandardOutput()).trimmed();
        const auto error = QString::fromUtf8(process->readAllStandardError()).trimmed().left(240);
        process->deleteLater();
        if (status != QProcess::NormalExit || code || answer.isEmpty())
            emit quickFailed(id, error.isEmpty() ? tr("Writing request failed.") : error);
        else emit quickFinished(id, answer);
    });
    process->start(QString::fromLatin1(finn::kDeepSystemBinary), {"--quick", "--action", key});
    process->write(body.toUtf8());
    process->closeWriteChannel();
    return id;
}

namespace {

class FinnDesktopTranslator final : public QTranslator {
public:
    FinnDesktopTranslator(const QString& language, QObject* parent) : QTranslator(parent) {
        QFile catalog(QStringLiteral(":/finn/translations/i18n/%1.json").arg(language));
        if (catalog.open(QIODevice::ReadOnly)) {
            messages_ = QJsonDocument::fromJson(catalog.readAll()).object();
        }
    }

    bool isEmpty() const override { return messages_.isEmpty(); }

    QString translate(const char* context, const char* source,
                      const char* disambiguation, int n) const override {
        if (!context || !source || std::strcmp(context, "FinnOS") != 0 ||
            (disambiguation && *disambiguation) || n >= 0) return {};
        return messages_.value(QString::fromUtf8(source)).toString();
    }

private:
    QJsonObject messages_;
};

}  // namespace

LaunchOptions FinnQmlApp::parseArgs(int argc, char** argv) {
    LaunchOptions opt;
    for (int i = 1; i < argc; ++i) {
        const QString arg = QString::fromLocal8Bit(argv[i]);
        auto next_val = [&]() -> QString {
            if (i + 1 < argc) return QString::fromLocal8Bit(argv[++i]);
            return {};
        };
        if (arg == QLatin1String("--version")) {
            opt.show_version = true;
        } else if (arg == QLatin1String("--form-factor") || arg == QLatin1String("-f")) {
            opt.form_factor = next_val().trimmed().toLower();
        } else if (arg == QLatin1String("--screenshot")) {
            opt.screenshot_path = next_val();
        } else if (arg == QLatin1String("--screenshot-delay")) {
            opt.screenshot_delay_ms = std::max(100, next_val().toInt());
        } else if (arg == QLatin1String("--open")) {
            opt.open_panel = next_val().trimmed().toLower();
        } else if (arg == QLatin1String("--width")) {
            opt.width = next_val().toInt();
        } else if (arg == QLatin1String("--height")) {
            opt.height = next_val().toInt();
        } else if (arg == QLatin1String("--dark")) {
            opt.force_dark = true;
        } else if (arg == QLatin1String("--light")) {
            opt.force_light = true;
        } else if (arg == QLatin1String("--lock")) {
            opt.lock_on_start = true;
        }
    }
    return opt;
}

void FinnQmlApp::configureEnvironment(const QString& app_id) {
    Q_UNUSED(app_id);
    // Point FINN_ICON_DIR to local repo assets if running uninstalled on dev host.
    if (qEnvironmentVariableIsEmpty("FINN_ICON_DIR")) {
        const QStringList candidates = {
            QDir::currentPath() + QStringLiteral("/assets/icons"),
            QStringLiteral("/usr/share/finn/icons"),
        };
        for (const QString& dir : candidates) {
            if (QFileInfo::exists(dir)) {
                qputenv("FINN_ICON_DIR", dir.toUtf8());
                break;
            }
        }
    }
    // Use Qt Quick Controls Basic style as lightweight zero-overhead base so
    // our custom FinnUI controls own every single pixel with minimal RAM.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        qputenv("QT_QUICK_CONTROLS_STYLE", "Basic");
    }
}

FinnQmlApp::FinnQmlApp(int& argc, char** argv,
                       const QString& app_id,
                       const QString& display_name,
                       const QString& version)
    : app_([&]() -> int& {
          configureEnvironment(app_id);
          return argc;
      }(), argv),
      options_(parseArgs(argc, argv)),
      app_id_(app_id),
      version_(version) {
#ifdef QT_QUICKCONTROLS2_LIB
    // The session's QWidget style is a native plugin. Qt can also try to
    // import it as a QML module unless the Quick style is set explicitly.
    if (qgetenv("QT_STYLE_OVERRIDE") == "finn")
        QQuickStyle::setStyle(qEnvironmentVariable("QT_QUICK_CONTROLS_STYLE"));
#endif
    QGuiApplication::setApplicationName(app_id);
    watchDesktopLocale(display_name);
    QGuiApplication::setApplicationVersion(version);
    QGuiApplication::setOrganizationName(QStringLiteral("FinnOS"));
    QGuiApplication::setDesktopFileName(app_id);

    // Load Fixel Display font family only if fontconfig / platformtheme has not already provided it
    if (!QFontDatabase::families().contains(QStringLiteral("Fixel Display"), Qt::CaseInsensitive)) {
        const QStringList font_dirs = {
            QDir::currentPath() + QStringLiteral("/assets/fonts/FixelDisplay"),
            QCoreApplication::applicationDirPath() + QStringLiteral("/../assets/fonts/FixelDisplay"),
            QCoreApplication::applicationDirPath() + QStringLiteral("/../../assets/fonts/FixelDisplay"),
            QStringLiteral("/usr/share/fonts/OTF"),
        };
        for (const QString& fd : font_dirs) {
            const QDir dir(fd);
            if (!dir.exists()) continue;
            const QStringList otfs = dir.entryList({QStringLiteral("FixelDisplay*.otf")}, QDir::Files);
            for (const QString& otf : otfs) {
                QFontDatabase::addApplicationFont(dir.filePath(otf));
            }
            if (!otfs.isEmpty()) break;
        }
    }
    QGuiApplication::setFont(finn::ui::finn_font(12.0));

    theme_ = register_finn_qml_engine(&engine_);
    if (app_id_ != "finn-greeter")
        setContextProperty("FinnAssistant", new AssistantBridge(&engine_));
    if (!options_.form_factor.isEmpty()) {
        theme_->setRuntimeFormFactorOverride(options_.form_factor);
    }
    if (options_.force_dark) {
        theme_->setRuntimeDarkOverride(true, true);
    } else if (options_.force_light) {
        theme_->setRuntimeDarkOverride(true, false);
    }

    engine_.rootContext()->setContextProperty(QStringLiteral("FinnLaunchWidth"), options_.width);
    engine_.rootContext()->setContextProperty(QStringLiteral("FinnLaunchHeight"), options_.height);
    engine_.rootContext()->setContextProperty(QStringLiteral("FinnLaunchOpenPanel"), options_.open_panel);
    engine_.rootContext()->setContextProperty(QStringLiteral("FinnLaunchLocked"), options_.lock_on_start);
}

void FinnQmlApp::watchDesktopLocale(const QString& display_name) {
    const QStringList paths = {
        QDir::home().filePath(QString::fromLatin1(finn::kUserLocaleRel)),
        QStringLiteral("/etc/locale.conf"),
    };
    auto* watcher = new QFileSystemWatcher(&app_);
    auto* timer = new QTimer(&app_);
    timer->setSingleShot(true);
    timer->setInterval(60);

    auto refresh = [this, watcher, paths, display_name, previous = QString(),
                    translator = static_cast<FinnDesktopTranslator*>(nullptr)]() mutable {
        QStringList files;
        QStringList directories;
        for (const QString& path : paths) {
            if (QFileInfo::exists(path)) files.append(path);
            QDir parent = QFileInfo(path).absoluteDir();
            while (!parent.exists() && parent.cdUp()) {}
            if (parent.exists() && !directories.contains(parent.absolutePath())) {
                directories.append(parent.absolutePath());
            }
        }
        for (const QString& path : watcher->directories()) {
            if (!directories.contains(path)) watcher->removePath(path);
        }
        for (const QString& path : directories) {
            if (!watcher->directories().contains(path)) watcher->addPath(path);
        }
        // A settings save can atomically replace the watched file.
        for (const QString& path : files) {
            if (!watcher->files().contains(path)) watcher->addPath(path);
        }

        const QString preference = QString::fromStdString(finn::sys::configured_locale());
        if (previous == preference && !previous.isNull()) return;
        previous = preference.isNull() ? QStringLiteral("") : preference;
        const QLocale locale = preference.isEmpty()
            ? QLocale::system() : QLocale(preference.section(QLatin1Char('.'), 0, 0));
        QLocale::setDefault(locale);

        if (translator) {
            app_.removeTranslator(translator);
            delete translator;
        }
        translator = new FinnDesktopTranslator(locale.name().section(QLatin1Char('_'), 0, 0), &app_);
        if (!translator->isEmpty()) app_.installTranslator(translator);
        QGuiApplication::setApplicationDisplayName(
            QCoreApplication::translate("FinnOS", display_name.toUtf8().constData()));
        engine_.setUiLanguage(locale.bcp47Name());
        engine_.retranslate();
    };
    refresh();
    QObject::connect(timer, &QTimer::timeout, &app_, std::move(refresh));
    QObject::connect(watcher, &QFileSystemWatcher::fileChanged, timer, [timer] { timer->start(); });
    QObject::connect(watcher, &QFileSystemWatcher::directoryChanged, timer, [timer] { timer->start(); });
}

void FinnQmlApp::setContextProperty(const QString& name, QObject* obj) {
    engine_.rootContext()->setContextProperty(name, obj);
}

void FinnQmlApp::setContextProperty(const QString& name, const QVariant& value) {
    engine_.rootContext()->setContextProperty(name, value);
}

bool FinnQmlApp::load(const QUrl& qml_url) {
    if (options_.show_version) {
        std::printf("%s %s\n", qPrintable(app_id_), qPrintable(version_));
        return true;
    }

    bool ok = true;
    QObject::connect(
        &engine_, &QQmlApplicationEngine::objectCreationFailed, &app_,
        [&ok]() { ok = false; }, Qt::DirectConnection);
    engine_.load(qml_url);
    if (!ok || engine_.rootObjects().isEmpty()) {
        return false;
    }

    if (auto* win = qobject_cast<QQuickWindow*>(engine_.rootObjects().first())) {
        if (app_id_ != "finn-greeter" && app_id_ != "finn-shell" && app_id_ != "finn-deepsystem") {
            auto* shortcut = new QShortcut(QKeySequence("Ctrl+Shift+Space"), win);
            QObject::connect(shortcut, &QShortcut::activated, win, [this, win] {
                const auto hints = QInputMethod::queryFocusObject(Qt::ImHints, {}).toUInt();
                QString draft;
                if ((app_id_ == "finn-notes" || app_id_ == "finn-viewer") &&
                    !(hints & (Qt::ImhHiddenText | Qt::ImhSensitiveData))) {
                    const QString selected = QInputMethod::queryFocusObject(Qt::ImCurrentSelection, {}).toString();
                    if (!selected.isEmpty()) draft = selected.left(7200) + "\n";
                }
                AssistantBridge bridge;
                if (!bridge.open("chat", draft))
                    QMetaObject::invokeMethod(win, "showToast",
                        Q_ARG(QVariant, QVariant("DeepSystem unavailable")), Q_ARG(QVariant, QVariant("error")));
            });
        }
        if (options_.width > 0 && options_.height > 0) {
            win->resize(options_.width, options_.height);
        }
        if (!options_.screenshot_path.isEmpty()) {
            const QString out_path = options_.screenshot_path;
            QTimer::singleShot(options_.screenshot_delay_ms, win, [win, out_path]() {
                const QImage img = win->grabWindow();
                if (!img.isNull()) {
                    QDir().mkpath(QFileInfo(out_path).absolutePath());
                    img.save(out_path, "PNG");
                    std::fprintf(stderr, "finn: saved screenshot %s (%dx%d)\n",
                                 qPrintable(out_path), img.width(), img.height());
                } else {
                    std::fprintf(stderr, "finn: grabWindow() returned null image\n");
                }
                QCoreApplication::quit();
            });
        }
    }
    return true;
}

int FinnQmlApp::exec() {
    if (options_.show_version) return 0;
    return app_.exec();
}

}  // namespace finn::ui::qml
