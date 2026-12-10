// finn-greeter: the machine's login surface.
//
// It is a Wayland client like any other, with one difference: the account it
// signs in is not the account it runs as. Every decision — whether a password
// matches, whether a session may start, whether a change is due — belongs to
// finn-login-auth; this program collects a credential and shows the answer.

#include "greeter_controller.hpp"
#include "ui/qml/finn_qml_app.hpp"

#include <QUrl>

#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-greeter 1.0.0");
            return 0;
        }
    }

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-greeter"),
                                  QStringLiteral("FinnOS login"),
                                  QStringLiteral("1.0.0"));

    auto* controller = new finn::apps::GreeterController(&app.engine());
    app.setContextProperty(QStringLiteral("GreeterCtrl"), controller);

    if (!app.load(QUrl(QStringLiteral("qrc:/qt/qml/FinnGreeter/Greeter.qml")))) {
        std::fprintf(stderr, "finn-greeter: failed to load Greeter.qml\n");
        return 1;
    }

    return app.exec();
}
