#include "shell/popover_blur.hpp"

#include <QGuiApplication>
#include <cassert>

int main(int argc, char** argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QGuiApplication app(argc, argv);
    QQuickItem panel;
    panel.setPosition({100, 80});
    panel.setTransformOrigin(QQuickItem::TopLeft);
    panel.setScale(1.5);
    panel.setOpacity(0.5);
    QQuickItem field(&panel);
    field.setPosition({25, 0});
    field.setSize({300, 44});
    QQuickItem card(&panel);
    card.setPosition({0, 58});
    card.setSize({350, 228});

    finn::shell::PopoverBlur pill{&panel, &field, 22, {}};
    finn::shell::PopoverBlur results{&panel, &card, 12, {}};
    assert(pill.refresh() && results.refresh());
    assert(pill.bounds == QRectF(137.5, 80, 450, 66));
    assert(results.bounds == QRectF(100, 167, 525, 342));
    assert(pill.scaled_radius == 33 && results.scaled_radius == 18);
    assert(pill.opacity == 0.5 && results.opacity == 0.5);
    assert(!pill.refresh() && !results.refresh());

    // A display scale change can happen after the spring has settled.
    panel.setOpacity(1);
    assert(results.refresh());
    panel.setScale(1);
    assert(results.refresh());
    assert(results.bounds == QRectF(100, 138, 350, 228));
    assert(results.scaled_radius == 12);
    panel.setY(90);
    assert(results.refresh() && results.bounds.y() == 148);

    // An interrupted fade can reverse without snapping to full opacity.
    panel.setOpacity(0.25);
    assert(results.refresh() && results.opacity == 0.25);
    panel.setOpacity(0.05);
    assert(results.refresh() && results.opacity == 0);
    assert(!results.refresh());
    panel.setOpacity(0.4);
    assert(results.refresh() && results.opacity == 0.4);
    panel.setVisible(false);
    assert(results.refresh() && results.opacity == 0);
}
