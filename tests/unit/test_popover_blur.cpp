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

    // Dock delegates share their parent's transform. During a fast icon
    // crossing both the old preview and the next tooltip can be visible.
    QQuickItem dock;
    dock.setTransformOrigin(QQuickItem::TopLeft);
    dock.setScale(0.75);
    dock.setPosition({475, 646});
    QQuickItem tip(&dock);
    tip.setPosition({120, 85});
    tip.setSize({46, 28});
    tip.setVisible(false);
    std::vector<finn::shell::PopoverBlur> hovers{{&tip, &tip, 8, {}}};
    {
        QQuickItem preview(&dock);
        preview.setSize({205, 148});
        hovers.push_back({&preview, &preview, 12, {}});
        assert(refresh_blurs(hovers));
        assert(hovers[0].opacity == 0);
        assert(hovers[1].bounds == QRectF(475, 646, 153.75, 111));
        assert(hovers[1].scaled_radius == 9);
        assert(!refresh_blurs(hovers));
        tip.setVisible(true);
        preview.setOpacity(0.3);
        assert(refresh_blurs(hovers));
        assert(hovers[0].bounds == QRectF(565, 709.75, 34.5, 21));
        assert(hovers[1].opacity == preview.opacity());
        dock.setScale(1);
        dock.setY(625);
        assert(refresh_blurs(hovers));
        assert(hovers[1].bounds == QRectF(475, 625, 205, 148));
        assert(hovers[0].bounds == QRectF(595, 710, 46, 28));
    }
    assert(refresh_blurs(hovers) && hovers.size() == 1);
    dock.setVisible(false);
    assert(refresh_blurs(hovers) && hovers.front().opacity == 0);
    assert(!refresh_blurs(hovers));

    finn::shell::DockFrame frame;
    assert(!frame.refresh());
    {
        QQuickItem scene;
        QQuickItem bar(&scene);
        bar.setTransformOrigin(QQuickItem::Center);
        bar.setPosition({326, 752});
        bar.setSize({671, 44});
        bar.setScale(0.75);
        bar.setProperty("dockProgress", 1.0);
        QQuickItem icons(&bar);
        icons.setPosition({2, 0});
        icons.setSize({208, 44});
        frame.dock = &bar;
        frame.apps = &icons;
        assert(frame.refresh() && !frame.refresh());
        assert(frame.bounds == QRectF(409.875, 757.5, 503.25, 33));
        assert(frame.progress == 1.0 && frame.scale() == 0.75);
        assert(frame.iconCenter(4, false) == QPointF(552.375, 774));
        bar.setScale(1);
        bar.setProperty("dockProgress", 0.45);
        icons.setX(-24.5);
        assert(frame.refresh() && frame.progress == 0.45);
        assert(frame.iconCenter(4, false) == QPointF(489.5, 774));
        assert(frame.iconCenter(5, true) == QPointF(542.5, 774));
        bar.setVisible(false);
        assert(frame.refresh() && frame.bounds.isEmpty() && frame.icons.isEmpty());
        bar.setVisible(true);
        assert(frame.refresh() && !frame.icons.isEmpty());
    }
    assert(frame.refresh() && frame.bounds.isEmpty() && frame.icons.isEmpty());
}
