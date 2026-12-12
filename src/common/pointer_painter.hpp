#pragma once

#include "comp/core/pointer_morph.hpp"
#include <QImage>
#include <QPainter>

namespace finn::comp {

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

}  // namespace finn::comp
