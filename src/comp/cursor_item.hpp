// GPU-composited Figma vector cursor item for finn-comp.
// Paints continuous spring-morphed Figma pointers and the self-animating
// Loading spinner at the topmost compositor layer (above SessionLock).

#ifndef FINN_COMP_CURSOR_ITEM_HPP
#define FINN_COMP_CURSOR_ITEM_HPP

#include "comp/core/pointer_morph.hpp"

#include <QImage>
#include <QPainter>
#include <QQuickPaintedItem>

namespace finn::comp {

class CompositorServer;

// Shared vector painter for a canonical 28x28 PointerMorphFrame into any QPainter target.
void paint_pointer_morph_frame(QPainter* painter,
                               const PointerMorphFrame& frame,
                               qreal target_size,
                               bool dark_theme,
                               qreal opacity = 1.0);

// Renders a canonical Figma shape at `size x size` for shape classification / previews.
QImage render_pointer_shape_image(PointerShape shape,
                                  int size,
                                  bool dark_theme,
                                  double loading_angle_rad = 0.0);

class CompositorCursorItem : public QQuickPaintedItem {
    Q_OBJECT

    Q_PROPERTY(QObject* server READ server WRITE setServer NOTIFY serverChanged)
    Q_PROPERTY(bool darkTheme READ darkTheme WRITE setDarkTheme NOTIFY darkThemeChanged)
    Q_PROPERTY(int cursorVersion READ cursorVersion WRITE setCursorVersion NOTIFY cursorVersionChanged)

public:
    explicit CompositorCursorItem(QQuickItem* parent = nullptr);

    QObject* server() const { return server_; }
    void setServer(QObject* s);

    bool darkTheme() const { return dark_theme_; }
    void setDarkTheme(bool dark);

    int cursorVersion() const { return cursor_version_; }
    void setCursorVersion(int v);

    void paint(QPainter* painter) override;

signals:
    void serverChanged();
    void darkThemeChanged();
    void cursorVersionChanged();

private:
    QObject* server_ = nullptr;
    bool dark_theme_ = false;
    int cursor_version_ = 0;
};

}  // namespace finn::comp

#endif  // FINN_COMP_CURSOR_ITEM_HPP
