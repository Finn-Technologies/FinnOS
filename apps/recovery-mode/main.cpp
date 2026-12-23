// FinnOS Recovery Mode (recovery-mode).

#include <FinnSDK/FinnSDK.hpp>

#include "common/paths.hpp"
#include "finn_terminal_widget.hpp"
#include "recovery/recovery_engine.hpp"
#include "system/desktop_services.hpp"
#include "system/sys_files.hpp"
#include "world_keyboards.hpp"

#include <QAbstractButton>
#include <QCollator>
#include <QDialog>
#include <QDir>
#include <QElapsedTimer>
#include <QEnterEvent>
#include <QFile>
#include <QFileInfo>
#include <QFontMetrics>
#include <QGuiApplication>
#include <QHBoxLayout>

#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QLocale>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPlainTextEdit>
#include <QPointer>
#include <QProcess>
#include <QPushButton>
#include <QRegularExpression>
#include <QResizeEvent>
#include <QScreen>
#include <QScrollArea>
#include <QScrollBar>
#include <QShortcut>
#include <QSlider>
#include <QStandardPaths>
#include "common/pointer_painter.hpp"
#include <QPropertyAnimation>
#include <QFutureWatcher>
#include <QtConcurrentRun>
#include <QWindow>
#include <QTimer>
#include <QTranslator>
#include <QVBoxLayout>
#include <algorithm>
#include <cmath>
#include <csignal>
#include <functional>
#include <limits>

namespace {

using namespace finn::ui;
using namespace finn::recovery;

QFont oobe_font(int pixel_size, QFont::Weight weight = QFont::Normal,
                qreal letter_spacing = 0.0) {
    QFont f = finn_font_px(pixel_size, weight);
    if (letter_spacing != 0.0) {
        f.setLetterSpacing(QFont::AbsoluteSpacing, letter_spacing);
    }
    return f;
}

int display_frame_interval_ms() {
    if (QScreen* screen = QGuiApplication::primaryScreen()) {
        const qreal hz = screen->refreshRate();
        if (hz >= 30.0 && hz <= 240.0) {
            return std::clamp(static_cast<int>(std::floor(1000.0 / hz)), 4, 16);
        }
    }
    return 16;
}

enum class OobeForm { Phone, Tablet, Desktop };

int oobe_screen_width() {
    bool ok = false;
    const int simulated = qgetenv("FINN_SIM_WIDTH").toInt(&ok);
    if (ok && simulated > 0) return simulated;
    if (QScreen* screen = QGuiApplication::primaryScreen()) {
        const int w = screen->availableGeometry().width();
        if (w > 0) return w;
    }
    return 1280;
}

OobeForm oobe_form() {
    const QByteArray ov = qgetenv("FINN_FORM_FACTOR").trimmed().toLower();
    if (ov == "phone") return OobeForm::Phone;
    if (ov == "tablet") return OobeForm::Tablet;
    if (ov == "desktop") return OobeForm::Desktop;
    const int w = oobe_screen_width();
    if (w <= finn::ui::breakpoints::bp_phone_max) return OobeForm::Phone;
    if (w <= finn::ui::breakpoints::bp_tablet_max) return OobeForm::Tablet;
    return OobeForm::Desktop;
}

int oobe_gutter() {
    switch (oobe_form()) {
        case OobeForm::Phone:   return 16;
        case OobeForm::Tablet:  return 24;
        case OobeForm::Desktop: return 80;
    }
    return 80;
}

int oobe_content_width() {
    return qMax(240, qMin(350, oobe_screen_width() - 2 * oobe_gutter()));
}

void set_wrapped_label_text(QLabel* lbl, const QString& text) {
    if (!lbl) return;
    lbl->setText(text);
    const int w = lbl->width() > 0 ? lbl->width() : lbl->maximumWidth();
    if (w > 0 && w < QWIDGETSIZE_MAX) {
        const QFontMetrics fm(lbl->font());
        const QRect br = fm.boundingRect(
            0, 0, w, 1000,
            static_cast<int>(lbl->alignment()) | Qt::TextWordWrap, text);
        lbl->setMinimumHeight(std::max(fm.lineSpacing() + 6, br.height() + 10));
    }
    lbl->updateGeometry();
}

// Exact OOBE Branding Header (Figma 36:45, used on Completion screen).
class OobeBrandingHeader final : public QWidget {
    Q_OBJECT
public:
    explicit OobeBrandingHeader(QWidget* parent = nullptr) : QWidget(parent) {
        setFixedSize(116, 26);
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
    }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const QColor ink = t.ink;
        FinnThemeManager::instance().paintIcon(
            &p, QRectF(0.0, 3.0, 20.0, 20.0),
            t.dark ? QStringLiteral("finn-logo-light") : QStringLiteral("finn-logo-dark"),
            ink);
        p.setFont(oobe_font(19, QFont::DemiBold, -0.35));
        p.setPen(ink);
        p.drawText(QRectF(29.0, 0.0, width() - 29.0, height()),
                   Qt::AlignLeft | Qt::AlignVCenter, QStringLiteral("FinnOS"));
    }
};

// Exact OOBE circular 56x56 chevron navigation button.
class OobeCircleNavButton final : public QAbstractButton {
    Q_OBJECT
public:
    OobeCircleNavButton(bool is_back, bool filled_by_default,
                        QWidget* parent = nullptr)
        : QAbstractButton(parent),
          is_back_(is_back),
          filled_default_(filled_by_default) {
        setFixedSize(56, 56);
        setFocusPolicy(Qt::StrongFocus);
        setAccessibleName(is_back ? tr("Back") : tr("Next"));
        setCursor(Qt::PointingHandCursor);
        setAttribute(Qt::WA_Hover, true);
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
        const int interval_ms = display_frame_interval_ms();
        const qreal dt_scale = static_cast<qreal>(interval_ms) / 16.0;
        const qreal k_h = 1.0 - std::pow(1.0 - 0.28, dt_scale);
        const qreal k_p = 1.0 - std::pow(1.0 - 0.36, dt_scale);
        anim_timer_.setTimerType(Qt::PreciseTimer);
        anim_timer_.setInterval(interval_ms);
        connect(&anim_timer_, &QTimer::timeout, this, [this, k_h, k_p]() {
            const qreal target_h = hovered_ ? 1.0 : 0.0;
            const qreal target_p = isDown() ? 1.0 : 0.0;
            if (FinnThemeManager::instance().reducedMotion()) {
                hover_t_ = target_h;
                press_t_ = target_p;
            }
            hover_t_ += (target_h - hover_t_) * k_h;
            press_t_ += (target_p - press_t_) * k_p;
            if (std::abs(target_h - hover_t_) < 0.01 &&
                std::abs(target_p - press_t_) < 0.01) {
                hover_t_ = target_h;
                press_t_ = target_p;
                anim_timer_.stop();
            }
            update();
        });
    }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);

        const qreal micro_scale = 1.0 + 0.045 * hover_t_ - 0.095 * press_t_;
        const QPointF center(width() * 0.5, height() * 0.5);
        p.translate(center);
        p.scale(micro_scale, micro_scale);
        p.translate(-center);

        const QRectF circle_r = QRectF(rect()).adjusted(1.5, 1.5, -1.5, -1.5);
        const bool en = isEnabled();

        if (filled_default_ || en) {
            p.setPen(t.high_contrast ? QPen(t.ink, 2.0) : QPen(t.hair, 1.0));
            p.setBrush(filled_default_ ? QBrush(t.tile) : QBrush(Qt::NoBrush));
            p.drawEllipse(circle_r);
        }
        if (en) {
            // These tokens are translucent overlays. Opaque RGB interpolation
            // would make the arrow disappear on both light and dark surfaces.
            p.setPen(Qt::NoPen);
            auto overlay = [&](QColor color, qreal strength) {
                if (strength <= 0.0) return;
                color.setAlphaF(color.alphaF() * strength);
                p.setBrush(color);
                p.drawEllipse(circle_r);
            };
            overlay(t.surface_hover, hover_t_ * (1.0 - press_t_));
            overlay(t.surface_pressed, press_t_);
        }
        if (hasFocus()) {
            p.setPen(QPen(t.accent, 2.0));
            p.setBrush(Qt::NoBrush);
            p.drawEllipse(circle_r.adjusted(1.0, 1.0, -1.0, -1.0));
        }

        QColor stroke_col = t.ink;
        if (!en) stroke_col.setAlpha(72);

        p.save();
        p.translate(10.0, 10.0);
        if (is_back_) {
            p.translate(36.0, 0.0);
            p.scale(-1.0, 1.0);
        }
        QPainterPath chev;
        chev.moveTo(13.0, 29.0);
        chev.cubicTo(13.0, 29.0, 24.0, 20.8987, 24.0, 18.0);
        chev.cubicTo(24.0, 15.1011, 13.0, 7.0, 13.0, 7.0);
        p.setBrush(Qt::NoBrush);
        p.setPen(QPen(stroke_col, 2.25, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p.drawPath(chev);
        p.restore();
    }

    void enterEvent(QEnterEvent*) override { hovered_ = true; if (!anim_timer_.isActive()) anim_timer_.start(); }
    void leaveEvent(QEvent*) override { hovered_ = false; if (!anim_timer_.isActive()) anim_timer_.start(); }
    void mousePressEvent(QMouseEvent* e) override { QAbstractButton::mousePressEvent(e); if (!anim_timer_.isActive()) anim_timer_.start(); }
    void mouseReleaseEvent(QMouseEvent* e) override { QAbstractButton::mouseReleaseEvent(e); if (!anim_timer_.isActive()) anim_timer_.start(); }

private:
    bool is_back_ = false;
    bool filled_default_ = false;
    bool hovered_ = false;
    qreal hover_t_ = 0.0;
    qreal press_t_ = 0.0;
    QTimer anim_timer_;
};

// Exact OOBE "Get started" / "Restart now" action pill.
class OobeGetStartedPill final : public QAbstractButton {
    Q_OBJECT
public:
    explicit OobeGetStartedPill(const QString& label, QWidget* parent = nullptr)
        : QAbstractButton(parent) {
        setText(label);
        setAccessibleName(label);
        setFocusPolicy(Qt::TabFocus);
        setFixedSize(176, 46);
        setCursor(Qt::PointingHandCursor);
        setAttribute(Qt::WA_Hover, true);
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
    }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const QRectF r = QRectF(rect()).adjusted(1.0, 1.0, -1.0, -1.0);
        QColor bg = t.accent;
        if (isDown()) bg = bg.darker(114);
        else if (hovered_) bg = t.dark ? bg.lighter(110) : bg.darker(106);
        p.setBrush(bg);
        p.setPen(hasFocus() ? QPen(t.ink, 2.0) : Qt::NoPen);
        p.drawRoundedRect(r, 22.0, 22.0);
        p.setFont(oobe_font(15, QFont::DemiBold, -0.1));
        p.setPen(QColor(Qt::white));
        p.drawText(rect(), Qt::AlignCenter, text());
    }
    void enterEvent(QEnterEvent*) override { hovered_ = true; update(); }
    void leaveEvent(QEvent*) override { hovered_ = false; update(); }

private:
    bool hovered_ = false;
};

// Exact OOBE selectable 350x37 pill row. No right-side description: the
// row carries only its title (descriptions were removed as clutter).
class OobeOptionRow final : public QWidget {
    Q_OBJECT
public:
    OobeOptionRow(const QString& label, bool selected = false, QWidget* parent = nullptr)
        : QWidget(parent),
          label_(label),
          selected_(selected) {
        setFixedSize(oobe_content_width(), 44);
        setFocusPolicy(Qt::TabFocus);
        setAccessibleName(label);
        setCursor(Qt::PointingHandCursor);
        setAttribute(Qt::WA_Hover, true);
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
        sel_t_ = selected_ ? 1.0 : 0.0;
        const int interval_ms = display_frame_interval_ms();
        const qreal dt_scale = static_cast<qreal>(interval_ms) / 16.0;
        const qreal k_h = 1.0 - std::pow(1.0 - 0.28, dt_scale);
        const qreal k_s = 1.0 - std::pow(1.0 - 0.24, dt_scale);
        anim_timer_.setTimerType(Qt::PreciseTimer);
        anim_timer_.setInterval(interval_ms);
        connect(&anim_timer_, &QTimer::timeout, this, [this, k_h, k_s]() {
            const qreal target_h = hovered_ ? 1.0 : 0.0;
            const qreal target_s = selected_ ? 1.0 : 0.0;
            if (FinnThemeManager::instance().reducedMotion()) {
                hover_t_ = target_h;
                sel_t_ = target_s;
            }
            hover_t_ += (target_h - hover_t_) * k_h;
            sel_t_ += (target_s - sel_t_) * k_s;
            if (std::abs(target_h - hover_t_) < 0.01 &&
                std::abs(target_s - sel_t_) < 0.01) {
                hover_t_ = target_h;
                sel_t_ = target_s;
                anim_timer_.stop();
            }
            update();
        });
    }

    void setSelected(bool selected) {
        if (selected_ == selected) return;
        selected_ = selected;
        if (!isVisible() || FinnThemeManager::instance().reducedMotion()) {
            sel_t_ = selected_ ? 1.0 : 0.0;
            update();
        } else if (!anim_timer_.isActive()) {
            anim_timer_.start();
        }
    }
    bool isSelected() const { return selected_; }

signals:
    void clicked();

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);

        const QRectF row(0.5, 0.5, width() - 1.0, height() - 1.0);
        constexpr qreal radius = 10.0;
        QColor hover = pressed_ ? t.surface_pressed : t.surface_hover;
        if (!pressed_) hover.setAlphaF(hover.alphaF() * hover_t_);
        p.setPen(Qt::NoPen);
        p.setBrush(hover);
        p.drawRoundedRect(row, radius, radius);
        if (sel_t_ > 0.0) {
            p.save();
            p.setOpacity(sel_t_);
            p.setBrush(QColor::fromRgba(t.dark ? finn::ui::colors::oobe_selected_dark
                                              : finn::ui::colors::oobe_selected_light));
            p.setPen(QPen(t.high_contrast ? t.ink : t.hair, 1.0));
            p.drawRoundedRect(row, radius, radius);
            p.restore();
        }
        if (hasFocus()) {
            p.setPen(QPen(t.accent, 2.0));
            p.setBrush(Qt::NoBrush);
            p.drawRoundedRect(row.adjusted(1.5, 1.5, -1.5, -1.5), radius - 1.5, radius - 1.5);
        }

        constexpr int text_left = 14;
        const int text_right = width() - 38;
        const int label_width = text_right - text_left;
        p.setFont(oobe_font(15, selected_ ? QFont::DemiBold : QFont::Medium, -0.1));
        p.setPen(isEnabled() ? t.ink : t.dim);
        p.drawText(QRectF(text_left, 0, label_width, height()),
                   Qt::AlignLeft | Qt::AlignVCenter,
                   p.fontMetrics().elidedText(label_, Qt::ElideRight, label_width));

        if (selected_) {
            const QPointF centre(width() - 19.0, height() / 2.0);
            QPainterPath check;
            check.moveTo(centre + QPointF(-4.5, 0.2));
            check.lineTo(centre + QPointF(-1.2, 3.4));
            check.lineTo(centre + QPointF(4.8, -3.4));
            p.setPen(QPen(t.accent, 2.0, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            p.drawPath(check);
        }
    }

    void hideEvent(QHideEvent* e) override {
        anim_timer_.stop();
        sel_t_ = selected_ ? 1.0 : 0.0;
        hover_t_ = 0.0;
        hovered_ = false;
        pressed_ = false;
        QWidget::hideEvent(e);
    }

    void enterEvent(QEnterEvent*) override {
        if (!isEnabled()) return;
        hovered_ = true;
        if (FinnThemeManager::instance().reducedMotion()) {
            hover_t_ = 1.0;
            update();
            return;
        }
        if (!anim_timer_.isActive()) anim_timer_.start();
    }
    void leaveEvent(QEvent*) override {
        hovered_ = false;
        pressed_ = false;
        if (FinnThemeManager::instance().reducedMotion()) {
            hover_t_ = 0.0;
            update();
            return;
        }
        if (!anim_timer_.isActive()) anim_timer_.start();
    }
    void mousePressEvent(QMouseEvent* e) override {
        if (isEnabled() && e->button() == Qt::LeftButton) { pressed_ = true; update(); }
        else QWidget::mousePressEvent(e);
    }
    void mouseReleaseEvent(QMouseEvent* e) override {
        if (isEnabled() && e->button() == Qt::LeftButton && pressed_) {
            pressed_ = false; update();
            if (rect().contains(e->pos())) emit clicked();
        } else QWidget::mouseReleaseEvent(e);
    }
    void keyPressEvent(QKeyEvent* e) override {
        if (isEnabled() && (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter || e->key() == Qt::Key_Space)) {
            emit clicked();
            return;
        }
        QWidget::keyPressEvent(e);
    }

private:
    QString label_;
    bool selected_ = false;
    bool hovered_ = false;
    bool pressed_ = false;
    qreal hover_t_ = 0.0;
    qreal sel_t_ = 0.0;
    QTimer anim_timer_;
};

// Exact OOBE 350x44 rounded input field.
class OobeInputField final : public QWidget {
    Q_OBJECT
public:
    OobeInputField(const QString& placeholder, bool password = false, QWidget* parent = nullptr)
        : QWidget(parent) {
        setFixedSize(oobe_content_width(), 44);
        auto* lay = new QHBoxLayout(this);
        lay->setContentsMargins(14, 4, 14, 4);
        lay->setSpacing(8);

        edit_ = new QLineEdit(this);
        edit_->setFrame(false);
        edit_->setPlaceholderText(placeholder);
        edit_->setAccessibleName(placeholder);
        edit_->setFont(oobe_font(15, QFont::Normal));
        if (password) edit_->setEchoMode(QLineEdit::Password);
        edit_->setStyleSheet(QStringLiteral("background: transparent; border: none;"));
        lay->addWidget(edit_, 1);

        connect(edit_, &QLineEdit::textChanged, this, [this]() { update(); });
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, &OobeInputField::syncColors);
        syncColors();
    }

    QLineEdit* lineEdit() const { return edit_; }
    QString text() const { return edit_->text(); }
    void setText(const QString& t) { edit_->setText(t); }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const bool focused = edit_->hasFocus();
        const qreal inset = focused ? 1.0 : 0.5;
        p.setPen(focused
                     ? QPen(t.accent, t.high_contrast ? 2.5 : 2.0)
                     : QPen(t.hair, t.high_contrast ? 2.0 : 1.0));
        p.setBrush(t.surface_input);
        p.drawRoundedRect(QRectF(inset, inset, width() - inset * 2.0, height() - inset * 2.0),
                          10.0, 10.0);
    }

private:
    void syncColors() {
        const auto& t = FinnThemeManager::instance().tokens();
        QPalette pal = edit_->palette();
        pal.setColor(QPalette::Text, t.ink);
        pal.setColor(QPalette::PlaceholderText, t.dim);
        edit_->setPalette(pal);
        update();
    }
    QLineEdit* edit_ = nullptr;
};

// Exact OOBE 350x44 toggle row (Figma 37:98).
class OobeToggleRow final : public QWidget {
    Q_OBJECT
public:
    OobeToggleRow(const QString& label, bool initial_checked, QWidget* parent = nullptr)
        : QWidget(parent) {
        setFixedSize(oobe_content_width(), 44);
        auto* lay = new QHBoxLayout(this);
        lay->setContentsMargins(14, 2, 12, 2);
        lay->setSpacing(12);

        label_ = new QLabel(label, this);
        label_->setFont(oobe_font(15, QFont::Medium, -0.1));
        lay->addWidget(label_, 1);

        toggle_ = new FinnToggle(initial_checked, this);
        toggle_->setAccessibleName(label);
        toggle_->setFocusPolicy(Qt::TabFocus);
        lay->addWidget(toggle_);

        connect(toggle_, &QAbstractButton::toggled, this, &OobeToggleRow::toggled);
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, &OobeToggleRow::syncColors);
        syncColors();
    }

    FinnToggle* toggle() const { return toggle_; }
    void setLabel(const QString& text) {
        if (label_) label_->setText(text);
        if (toggle_) toggle_->setAccessibleName(text);
    }

signals:
    void toggled(bool checked);

protected:
    void changeEvent(QEvent* ev) override {
        QWidget::changeEvent(ev);
        if (ev && ev->type() == QEvent::EnabledChange) syncColors();
    }

private:
    void syncColors() {
        const auto& t = FinnThemeManager::instance().tokens();
        QPalette pal = label_->palette();
        pal.setColor(QPalette::WindowText, isEnabled() ? t.ink : t.dim);
        label_->setPalette(pal);
        update();
    }
    QLabel* label_ = nullptr;
    FinnToggle* toggle_ = nullptr;
};


class OobeProgressiveList final : public QWidget {
    Q_OBJECT
public:
    explicit OobeProgressiveList(QWidget* parent = nullptr) : QWidget(parent) {
        setFixedWidth(oobe_content_width() + 6);
        setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Expanding);
        setAttribute(Qt::WA_TranslucentBackground, true);
        setAttribute(Qt::WA_NoSystemBackground, true);

        scroll_ = new QScrollArea(this);
        scroll_->setWidgetResizable(true);
        scroll_->setFrameShape(QFrame::NoFrame);
        scroll_->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
        scroll_->setVerticalScrollBarPolicy(Qt::ScrollBarAsNeeded);
        scroll_->viewport()->setAutoFillBackground(false);
        scroll_->viewport()->setAttribute(Qt::WA_TranslucentBackground, true);
        scroll_->setStyleSheet(QStringLiteral(
            "QWidget { background: transparent; border: none; }"
            "QScrollBar:vertical { width: 6px; background: transparent; }"
            "QScrollBar::handle:vertical { background: palette(mid); border-radius: 3px; min-height: 24px; }"
            "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; }"
            "QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical { background: transparent; }"));

        host_ = new QWidget(scroll_);
        host_->setAutoFillBackground(false);
        host_->setAttribute(Qt::WA_TranslucentBackground, true);
        list_lay_ = new QVBoxLayout(host_);
        list_lay_->setContentsMargins(0, 0, 0, 4);
        list_lay_->setSpacing(6);
        scroll_->setWidget(host_);

        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
    }

    QVBoxLayout* listLayout() const { return list_lay_; }
    QWidget* hostWidget() const { return host_; }
    void scrollToTop() { scroll_->verticalScrollBar()->setValue(0); }

protected:
    void resizeEvent(QResizeEvent* event) override {
        QWidget::resizeEvent(event);
        scroll_->setGeometry(rect());
    }

private:
    QScrollArea* scroll_ = nullptr;
    QWidget* host_ = nullptr;
    QVBoxLayout* list_lay_ = nullptr;
};

class QuietLink final : public QAbstractButton {
    Q_OBJECT
public:
    explicit QuietLink(QString text, bool destructive = false, QWidget* parent = nullptr)
        : QAbstractButton(parent), text_(std::move(text)), destructive_(destructive) {
        setCursor(Qt::PointingHandCursor);
        setAccessibleName(text_);
        setFixedHeight(32);
        setFont(oobe_font(13, QFont::Medium));
        setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
    }
    void setLabelText(const QString& t) { setAccessibleName(t); text_ = t; updateGeometry(); update(); }
    QSize sizeHint() const override { return QSize(fontMetrics().horizontalAdvance(text_) + 20, 32); }

protected:
    void enterEvent(QEnterEvent* e) override { hovered_ = true; update(); QAbstractButton::enterEvent(e); }
    void leaveEvent(QEvent* e) override { hovered_ = false; update(); QAbstractButton::leaveEvent(e); }
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        if ((hasFocus() || hovered_ || isDown()) && isEnabled()) {
            p.setPen(hasFocus() ? QPen(t.accent, 1.5) : Qt::NoPen);
            p.setBrush(isDown() ? t.surface_pressed : t.surface_hover);
            p.drawRoundedRect(QRectF(rect()).adjusted(0.5, 0.5, -0.5, -0.5), 8.0, 8.0);
        }
        p.setFont(font());
        QColor col = destructive_ ? t.danger : t.accent;
        if (!isEnabled()) col = t.dim;
        else if (destructive_ && !hovered_) col.setAlpha(216);
        p.setPen(col);
        p.drawText(rect(), Qt::AlignCenter, text_);
    }

private:
    QString text_;
    bool destructive_ = false;
    bool hovered_ = false;
};

// Rounded pill progress bar matching the FinnOS boot splash progress bar.
// Advances ONLY on real reported steps (never invents fake percentages).
class OobeProgressBar final : public QWidget {
    Q_OBJECT
public:
    explicit OobeProgressBar(QWidget* parent = nullptr) : QWidget(parent) {
        setFixedSize(oobe_content_width(), 6);
        const int interval_ms = display_frame_interval_ms();
        const double phase_step = 0.014 * (static_cast<double>(interval_ms) / 16.0);
        sweep_timer_.setTimerType(Qt::PreciseTimer);
        sweep_timer_.setInterval(interval_ms);
        connect(&sweep_timer_, &QTimer::timeout, this, [this, phase_step]() {
            if (has_progress_) {
                const double diff = target_progress_ - progress_;
                if (std::abs(diff) < 0.002) {
                    progress_ = target_progress_;
                    sweep_timer_.stop();
                } else {
                    progress_ += diff * 0.18;
                }
            } else {
                sweep_phase_ = std::fmod(sweep_phase_ + phase_step, 1.0);
            }
            update();
        });
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
    }

    void setIndeterminate() {
        has_progress_ = false;
        progress_ = 0.0;
        target_progress_ = 0.0;
        if (isVisible() && !FinnThemeManager::instance().reducedMotion()) sweep_timer_.start();
        update();
    }

    void setProgress(double fraction) {
        has_progress_ = true;
        target_progress_ = std::clamp(fraction, 0.0, 1.0);
        if (FinnThemeManager::instance().reducedMotion() || !isVisible()) {
            progress_ = target_progress_;
            sweep_timer_.stop();
        } else if (!sweep_timer_.isActive()) {
            sweep_timer_.start();
        }
        update();
    }

    void stop() {
        sweep_timer_.stop();
        update();
    }

protected:
    void hideEvent(QHideEvent* e) override {
        sweep_timer_.stop();
        QWidget::hideEvent(e);
    }

    void showEvent(QShowEvent* e) override {
        QWidget::showEvent(e);
        if (!has_progress_ && !FinnThemeManager::instance().reducedMotion()) {
            sweep_timer_.start();
        }
    }

    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const QRectF track(0.0, 0.0, width(), height());
        p.setPen(Qt::NoPen);
        p.setBrush(t.track);
        p.drawRoundedRect(track, height() * 0.5, height() * 0.5);

        p.setBrush(t.accent);
        if (has_progress_) {
            const qreal w = std::max<qreal>(height(), track.width() * progress_);
            if (progress_ > 0.0) {
                p.drawRoundedRect(QRectF(0.0, 0.0, w, height()), height() * 0.5, height() * 0.5);
            }
        } else {
            const qreal span = track.width() * 0.22;
            const qreal eased = 0.5 - 0.5 * std::cos(sweep_phase_ * 2.0 * 3.14159265358979323846);
            const qreal x = (track.width() - span) * eased;
            p.drawRoundedRect(QRectF(x, 0.0, span, height()), height() * 0.5, height() * 0.5);
        }
    }

private:
    bool has_progress_ = false;
    double progress_ = 0.0;
    double target_progress_ = 0.0;
    double sweep_phase_ = 0.0;
    QTimer sweep_timer_;
};

// Minimalist proportional disk partition bar.
class SlimPartitionBar final : public QWidget {
    Q_OBJECT
public:
    explicit SlimPartitionBar(QWidget* parent = nullptr) : QWidget(parent) {
        setFixedSize(oobe_content_width(), 10);
    }
    void setDisk(const DiskInfo& d) { disk_ = d; update(); }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const QRectF full = QRectF(rect());
        QPainterPath clip;
        clip.addRoundedRect(full, 5.0, 5.0);
        p.setClipPath(clip);
        p.fillRect(full, t.track);

        const std::uint64_t total = std::max<std::uint64_t>(1, disk_.size_bytes);
        qreal x = full.left();
        for (const auto& part : disk_.partitions) {
            if (part.is_extended) continue;
            const qreal seg_w = std::max<qreal>(6.0, full.width() *
                (static_cast<qreal>(part.size_bytes) / static_cast<qreal>(total)));
            QColor c = t.dim;
            if (part.is_esp) c = QColor(0xD9, 0x77, 0x06);
            else if (part.is_recovery_part) c = QColor(0x8B, 0x5C, 0xF6);
            else if (part.os_kind == OsKind::FinnOS) c = t.accent;
            else if (part.os_kind == OsKind::Windows) c = QColor(0x02, 0x84, 0xC7);
            else if (part.os_kind == OsKind::MacOS) c = QColor(0x64, 0x74, 0x8B);
            else if (part.os_kind == OsKind::Linux) c = QColor(0x16, 0xA3, 0x4A);
            p.fillRect(QRectF(x, full.top(), std::min(seg_w - 1.5, full.right() - x), full.height()), c);
            x += seg_w;
            if (x >= full.right()) break;
        }
    }

private:
    DiskInfo disk_;
};

// Embedded interactive draggable & resizable Terminal floating window
// backed by a real POSIX PTY + VT100/ANSI emulator (FinnTerminalWidget).
class RecoveryTerminalWindow final : public QWidget {
    Q_OBJECT
public:
    explicit RecoveryTerminalWindow(QWidget* parent = nullptr) : QWidget(parent) {
        resize(780, 490);
        setMinimumSize(460, 280);
        setMouseTracking(true);
        setAttribute(Qt::WA_StyledBackground, false);

        auto* root = new QVBoxLayout(this);
        root->setContentsMargins(1, 1, 1, 1);
        root->setSpacing(0);

        titlebar_ = new QWidget(this);
        titlebar_->setFixedHeight(38);
        auto* tb = new QHBoxLayout(titlebar_);
        tb->setContentsMargins(14, 0, 10, 0);
        tb->setSpacing(8);

        title_lbl_ = new QLabel(QStringLiteral("Terminal"), titlebar_);
        title_lbl_->setFont(oobe_font(13, QFont::Medium));
        title_lbl_->setStyleSheet(QStringLiteral("color: #EAEAEA; background: transparent;"));
        tb->addWidget(title_lbl_);
        tb->addStretch(1);

        class MiniTermBtn final : public QAbstractButton {
        public:
            MiniTermBtn(QString label, QColor hover_bg, QWidget* p)
                : QAbstractButton(p), label_(std::move(label)), hover_bg_(hover_bg) {
                setCursor(Qt::PointingHandCursor);
                setFixedSize(label_.size() <= 1 ? 26 : (static_cast<int>(label_.size()) * 8 + 16), 24);
            }
        protected:
            void enterEvent(QEnterEvent*) override { hov_ = true; update(); }
            void leaveEvent(QEvent*) override { hov_ = false; update(); }
            void paintEvent(QPaintEvent*) override {
                QPainter p(this);
                p.setRenderHint(QPainter::Antialiasing, true);
                p.setPen(Qt::NoPen);
                p.setBrush(hov_ ? hover_bg_ : QColor(255, 255, 255, 22));
                p.drawRoundedRect(rect(), 6.0, 6.0);
                p.setPen(QColor(0xEE, 0xEE, 0xEE));
                p.setFont(oobe_font(11, QFont::Medium));
                p.drawText(rect(), Qt::AlignCenter, label_);
            }
        private:
            QString label_;
            QColor hover_bg_;
            bool hov_ = false;
        };

        auto* btn_int = new MiniTermBtn(QStringLiteral("Ctrl+C"), QColor(217, 119, 6, 180), titlebar_);
        auto* btn_clr = new MiniTermBtn(tr("Clear"), QColor(255, 255, 255, 45), titlebar_);
        auto* btn_cls = new MiniTermBtn(QStringLiteral("\u00D7"), QColor(220, 38, 38, 210), titlebar_);
        tb->addWidget(btn_int);
        tb->addWidget(btn_clr);
        tb->addWidget(btn_cls);
        root->addWidget(titlebar_);

        term_ = new FinnTerminalWidget(this);
        root->addWidget(term_, 1);

        auto* foot = new QWidget(this);
        foot->setFixedHeight(16);
        foot->setAttribute(Qt::WA_TransparentForMouseEvents, true);
        root->addWidget(foot);

        connect(term_, &FinnTerminalWidget::titleChanged, this, [this](const QString& t) {
            if (title_lbl_ && !t.isEmpty()) title_lbl_->setText(t);
        });
        connect(term_, &FinnTerminalWidget::shellExited, this, [this](int) {
            QTimer::singleShot(150, this, [this]() {
                if (term_ && !term_->running()) term_->startShell();
            });
        });
        connect(btn_int, &QAbstractButton::clicked, this, [this]() {
            if (term_) { term_->sendControl(QStringLiteral("ctrl_c")); term_->setFocus(); }
        });
        connect(btn_clr, &QAbstractButton::clicked, this, [this]() {
            if (term_) { term_->clearScreen(); term_->setFocus(); }
        });
        connect(btn_cls, &QAbstractButton::clicked, this, &QWidget::hide);

        term_->startShell();
    }

    void focusTerminal() {
        if (term_) {
            if (!term_->running()) term_->startShell();
            term_->setFocus(Qt::OtherFocusReason);
        }
    }

protected:
    void paintEvent(QPaintEvent*) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        const QRectF r = QRectF(rect()).adjusted(0.5, 0.5, -0.5, -0.5);
        p.setBrush(QColor(0x16, 0x18, 0x1F, 252));
        p.setPen(QPen(QColor(255, 255, 255, 42), 1.0));
        p.drawRoundedRect(r, 14.0, 14.0);

        p.setPen(QPen(QColor(255, 255, 255, 85), 1.2, Qt::SolidLine, Qt::RoundCap));
        const int w = width(), h = height();
        p.drawLine(w - 13, h - 5, w - 5, h - 13);
        p.drawLine(w - 9, h - 5, w - 5, h - 9);
    }

    bool inResizeZone(const QPointF& pos) const {
        return pos.x() >= width() - 20 && pos.y() >= height() - 20;
    }

    void mousePressEvent(QMouseEvent* e) override {
        if (e->button() == Qt::LeftButton) {
            raise();
            if (inResizeZone(e->position())) {
                resizing_ = true;
                resize_start_global_ = e->globalPosition().toPoint();
                resize_start_size_ = size();
                e->accept();
                return;
            }
            if (e->position().y() <= 38.0) {
                dragging_ = true;
                drag_offset_ = e->globalPosition().toPoint() - pos();
                e->accept();
                return;
            }
        }
        QWidget::mousePressEvent(e);
    }

    void mouseMoveEvent(QMouseEvent* e) override {
        if (resizing_ && parentWidget()) {
            const QPoint delta = e->globalPosition().toPoint() - resize_start_global_;
            const int max_w = std::max(minimumWidth(), parentWidget()->width() - x() - 12);
            const int max_h = std::max(minimumHeight(), parentWidget()->height() - y() - 12);
            resize(std::clamp(resize_start_size_.width() + delta.x(), minimumWidth(), max_w),
                   std::clamp(resize_start_size_.height() + delta.y(), minimumHeight(), max_h));
            e->accept();
            return;
        }
        if (dragging_ && parentWidget()) {
            QPoint next = e->globalPosition().toPoint() - drag_offset_;
            next.setX(std::clamp(next.x(), 0, std::max(0, parentWidget()->width() - width())));
            next.setY(std::clamp(next.y(), 0, std::max(0, parentWidget()->height() - height())));
            move(next);
            e->accept();
            return;
        }
        setCursor(inResizeZone(e->position()) ? Qt::SizeFDiagCursor : Qt::ArrowCursor);
        QWidget::mouseMoveEvent(e);
    }

    void mouseReleaseEvent(QMouseEvent* e) override {
        dragging_ = false;
        resizing_ = false;
        QWidget::mouseReleaseEvent(e);
    }

private:
    QWidget* titlebar_ = nullptr;
    QLabel* title_lbl_ = nullptr;
    FinnTerminalWidget* term_ = nullptr;
    bool dragging_ = false;
    bool resizing_ = false;
    QPoint drag_offset_;
    QPoint resize_start_global_;
    QSize resize_start_size_;
};

// Direct display backends ignore XCURSOR_THEME. Keep the desktop hotspot
// attached to the input point even while the contour changes shape.
class FinnPointerOverlay final : public QWidget {
public:
    explicit FinnPointerOverlay(QWidget* parent) : QWidget(parent) {
        setAttribute(Qt::WA_TransparentForMouseEvents, true);
        setAttribute(Qt::WA_NoSystemBackground, true);
        setAttribute(Qt::WA_TranslucentBackground, true);
        setFocusPolicy(Qt::NoFocus);
        timer_.setTimerType(Qt::PreciseTimer);
        timer_.setInterval(display_frame_interval_ms());
        connect(&timer_, &QTimer::timeout, this, [this] {
            const double dt = elapsed_.nsecsElapsed() / 1e9;
            elapsed_.restart();
            if (!morph_.step(dt)) timer_.stop();
            placeFrame();
        });
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, &FinnPointerOverlay::syncTheme);
        qApp->installEventFilter(this);
        syncTheme();
    }

protected:
    bool eventFilter(QObject* obj, QEvent* e) override {
        if (!parentWidget()) return false;
        if (obj == parentWidget()->windowHandle() &&
            (e->type() == QEvent::MouseMove || e->type() == QEvent::MouseButtonPress ||
             e->type() == QEvent::MouseButtonRelease)) {
            track(static_cast<QMouseEvent*>(e)->globalPosition().toPoint());
        } else if (e->type() == QEvent::CursorChange || e->type() == QEvent::Enter) {
            if (auto* w = qobject_cast<QWidget*>(obj); w && w != this && w->window() == parentWidget())
                track(e->type() == QEvent::Enter
                          ? static_cast<QEnterEvent*>(e)->globalPosition().toPoint()
                          : parentWidget()->mapToGlobal(pos_));
        }
        return false;
    }

    void paintEvent(QPaintEvent*) override {
        QPainter painter(this);
        finn::comp::paint_pointer_morph_frame(&painter, morph_.evaluate(), width(),
                                            FinnThemeManager::instance().tokens().dark);
    }

private:
    void syncTheme() {
        const auto& t = FinnThemeManager::instance().tokens();
        morph_.set_reduced_motion(t.reduced_motion);
        setFixedSize(t.cursor_size, t.cursor_size);
        track(QCursor::pos());
    }

    void track(QPoint global) {
        using Shape = finn::comp::PointerShape;
        pos_ = parentWidget()->mapFromGlobal(global);
        auto* hit = parentWidget()->childAt(pos_);
        auto shape = Shape::Default;
        if (hit && hit->isEnabled()) {
            switch (hit->cursor().shape()) {
            case Qt::PointingHandCursor: shape = Shape::Pointer; break;
            case Qt::IBeamCursor: shape = Shape::Text; break;
            case Qt::SizeFDiagCursor: shape = Shape::ResizeNWSE; break;
            case Qt::SizeBDiagCursor: shape = Shape::ResizeNESW; break;
            case Qt::SizeHorCursor: shape = Shape::ResizeEW; break;
            case Qt::SizeVerCursor: shape = Shape::ResizeNS; break;
            case Qt::SizeAllCursor: shape = Shape::Move; break;
            case Qt::WaitCursor: case Qt::BusyCursor: shape = Shape::Loading; break;
            case Qt::ForbiddenCursor: shape = Shape::Forbidden; break;
            case Qt::CrossCursor: shape = Shape::Cross; break;
            default: break;
            }
        }
        if (shape != morph_.target_shape()) morph_.set_target(shape);
        if (morph_.is_animating() && !timer_.isActive()) {
            elapsed_.start();
            timer_.start();
        }
        placeFrame();
    }

    void placeFrame() {
        const auto frame = morph_.evaluate();
        const double scale = width() / finn::comp::kPointerCanonicalSize;
        move(pos_ - QPoint(qRound(frame.hot_x * scale), qRound(frame.hot_y * scale)));
        update();
    }

    finn::comp::PointerMorphController morph_;
    QTimer timer_;
    QElapsedTimer elapsed_;
    QPoint pos_;
};

bool signed_install_cmdline(const QByteArray& cmdline) {
    return cmdline.simplified().split(' ').contains("finn.secure=live");
}

bool german_recovery(const QString& requested, const QByteArray& cmdline, const QLocale& system) {
    if (!requested.isEmpty()) return requested == QLatin1String("de");
    // The live image may have only an English system locale.
    bool german = system.language() == QLocale::German;
    for (const auto& word : cmdline.simplified().split(' ')) {
        if (word == "finn.recovery.lang=de") german = true;
        if (word == "finn.recovery.lang=en") german = false;
    }
    return german;
}

struct RecoveryTranslations {
    QTranslator controls;
    QTranslator keyboards;

    bool installGerman() {
        if (!controls.load(QStringLiteral(":/recovery/recovery_de.qm")) ||
            !QCoreApplication::installTranslator(&controls)) return false;
        if (!keyboards.load(QStringLiteral(":/recovery/recovery_keyboards_de.qm")) ||
            !QCoreApplication::installTranslator(&keyboards)) {
            std::fputs("recovery-mode: German layout names unavailable, using system names\n", stderr);
        }
        return true;
    }
};

QString keyboard_name(const WorldKeyboardLayout& kb) {
    QString key = kb.xkb_layout;
    if (!kb.xkb_variant.isEmpty()) key += QLatin1Char(':') + kb.xkb_variant;
    const auto name = QCoreApplication::translate("RecoveryKeyboard", key.toUtf8().constData());
    return name.isEmpty() || name == key ? kb.display_name : name;
}

constexpr PlanText plan_text{[](const char* context, const char* source) {
    return QCoreApplication::translate(context, source).toStdString();
}};

// Keep the wire format and diagnostic log verbatim, including unfamiliar stages.
QString install_step_text(const QString& label) {
    static constexpr const char* steps[] = {
        QT_TRANSLATE_NOOP("RecoveryStep", "CHECK AND SHRINK FILESYSTEM"),
        QT_TRANSLATE_NOOP("RecoveryStep", "CHROOT & BOOTLOADER"),
        QT_TRANSLATE_NOOP("RecoveryStep", "DEPLOY BASE SYSTEM"),
        QT_TRANSLATE_NOOP("RecoveryStep", "FORMAT"),
        QT_TRANSLATE_NOOP("RecoveryStep", "FORMAT FINNOS ROOT (PRESERVING EXISTING OS)"),
        QT_TRANSLATE_NOOP("RecoveryStep", "FORMAT FINNOS ROOT (PRESERVING EXISTING OSES)"),
        QT_TRANSLATE_NOOP("RecoveryStep", "FORMAT SELECTED PARTITION (PRESERVING OTHER OSES)"),
        QT_TRANSLATE_NOOP("RecoveryStep", "FSTAB"),
        QT_TRANSLATE_NOOP("RecoveryStep", "MANAGED SETUP"),
        QT_TRANSLATE_NOOP("RecoveryStep", "MOUNT"),
        QT_TRANSLATE_NOOP("RecoveryStep", "MOUNT FOR BOOTLOADER REPAIR"),
        QT_TRANSLATE_NOOP("RecoveryStep", "PARTITION UNALLOCATED SPACE (PRESERVING EXISTING OSES)"),
        QT_TRANSLATE_NOOP("RecoveryStep", "PREPARE STORAGE"),
        QT_TRANSLATE_NOOP("RecoveryStep", "PREREQS"),
        QT_TRANSLATE_NOOP("RecoveryStep", "REPAIR BOOTLOADER"),
        QT_TRANSLATE_NOOP("RecoveryStep", "REPAIR COMPLETE"),
        QT_TRANSLATE_NOOP("RecoveryStep", "VERIFY"),
        QT_TRANSLATE_NOOP("RecoveryStep", "VERIFY OFFLINE OS IMAGE"),
    };
    for (const char* step : steps) {
        if (label == QLatin1String(step)) return QCoreApplication::translate("RecoveryStep", step);
    }
    static const QRegularExpression reinstall(QStringLiteral(R"(^REINSTALL \(PRESERVING USER DATA ON (.+)\)$)"));
    const auto match = reinstall.match(label);
    if (match.hasMatch()) {
        return QCoreApplication::translate("RecoveryStep", "REINSTALL (PRESERVING USER DATA ON %1)")
            .arg(match.captured(1));
    }
    return label;
}

bool owner_signed_live() {
    // These hints only restrict the choices. The backend independently verifies
    // the firmware state and signed payload before touching a disk.
    if (QFileInfo::exists(QString::fromLatin1(finn::kSecureLiveManifest))) return true;
    QFile cmdline(QStringLiteral("/proc/cmdline"));
    return cmdline.open(QIODevice::ReadOnly) && signed_install_cmdline(cmdline.readAll());
}

std::string live_iso_label() {
    QFile cmdline(QStringLiteral("/proc/cmdline"));
    if (!cmdline.open(QIODevice::ReadOnly)) return {};
    const QByteArray prefix("archisolabel=");
    for (const auto& word : cmdline.readAll().simplified().split(' ')) {
        if (word.startsWith(prefix)) return word.mid(prefix.size()).toStdString();
    }
    return {};
}
std::vector<DiskInfo> probe_system_disks() {
    QProcess p;
    p.start(QStringLiteral("lsblk"),
            {QStringLiteral("-J"), QStringLiteral("-b"), QStringLiteral("-o"),
             QStringLiteral("NAME,PATH,PKNAME,SIZE,TYPE,FSTYPE,LABEL,PARTLABEL,UUID,PARTUUID,PARTTYPE,PTTYPE,PTUUID,MOUNTPOINT,MOUNTPOINTS,MODEL,RO,RM,TRAN,ROTA,FSAVAIL,START")});
    if (!p.waitForFinished(2500) || p.exitStatus() != QProcess::NormalExit || p.exitCode() != 0) return {};
    const QByteArray raw = p.readAllStandardOutput();
    auto disks = parse_lsblk_json(std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())),
                                  {}, live_iso_label());
    for (auto& disk : disks) {
        // A hot-plugged replacement can have the same name, model and size.
        QFile sequence(QStringLiteral("/sys/class/block/%1/diskseq").arg(QString::fromStdString(disk.name)));
        if (sequence.open(QIODevice::ReadOnly)) disk.disk_sequence = sequence.readLine().trimmed().toStdString();
    }

    // Enrich non-live disks with exact unallocated free regions via parted (for Free Space dual-boot).
    if (!QStandardPaths::findExecutable(QStringLiteral("parted")).isEmpty()) {
        for (auto& d : disks) {
            if (d.is_live_medium || d.read_only) continue;
            QProcess pp;
            pp.start(QStringLiteral("parted"),
                     {QStringLiteral("-ms"), QString::fromStdString(d.path),
                      QStringLiteral("unit"), QStringLiteral("B"),
                      QStringLiteral("print"), QStringLiteral("free")});
            if (pp.waitForFinished(1500) && pp.exitCode() == 0) {
                const QByteArray out = pp.readAllStandardOutput();
                auto regs = parse_parted_free_regions(
                    std::string_view(out.constData(), static_cast<std::size_t>(out.size())));
                if (!regs.empty()) d.free_regions = std::move(regs);
            }
        }
    }
    return disks;
}

bool writable_disk(const DiskInfo& disk) {
    return !disk.path.empty() && !disk.is_live_medium && !disk.read_only;
}

QString drive_label(const DiskInfo& disk) {
    // The right edge can be elided. Keep the device and capacity ahead of duplicate model names.
    QStringList parts{QString::fromStdString(disk.path)};
    if (disk.size_bytes) parts << QLocale::c().formattedDataSize(disk.size_bytes, 1, QLocale::DataSizeIecFormat);
    if (disk.is_live_medium) parts << QCoreApplication::translate("RecoveryWindow", "Live media");
    else if (disk.read_only) parts << QCoreApplication::translate("RecoveryWindow", "Read-only");
    if (!disk.model.empty()) parts << QString::fromStdString(disk.model);
    return parts.join(QStringLiteral(" · "));
}

int first_installable_disk_index(const std::vector<DiskInfo>& disks) {
    for (int i = 0; i < static_cast<int>(disks.size()); ++i) {
        if (writable_disk(disks[static_cast<std::size_t>(i)])) return i;
    }
    return -1;
}

enum class ListPlacement { Standard, Centered };
QWidget* create_oobe_split_page(const QString& icon_name,
                                const QString& prompt_text,
                                const QString& sub_caption,
                                QWidget* right_column,
                                QLabel** out_sub = nullptr,
                                QLabel** out_prompt = nullptr,
                                ListPlacement placement = ListPlacement::Standard) {
    auto* page = new QWidget();
    page->setAutoFillBackground(false);

    const OobeForm form = oobe_form();
    const int gutter = oobe_gutter();

    auto* main_col = new QVBoxLayout(page);
    main_col->setContentsMargins(gutter, form == OobeForm::Phone ? gutter : 0,
                                 gutter, form == OobeForm::Phone ? 132 : 0);
    main_col->setSpacing(0);

    QBoxLayout* row = (form == OobeForm::Phone)
        ? static_cast<QBoxLayout*>(new QVBoxLayout())
        : static_cast<QBoxLayout*>(new QHBoxLayout());
    row->setContentsMargins(0, 0, 0, 0);
    row->setSpacing(form == OobeForm::Phone ? 12 : (form == OobeForm::Tablet ? 16 : 32));

    auto* left_host = new QWidget(page);
    auto* left = new QVBoxLayout(left_host);
    left->setContentsMargins(0, 0, 0, 0);
    left->setSpacing(0);
    if (form != OobeForm::Phone) left->addStretch(49);

    auto* icon_lbl = new QLabel(left_host);
    icon_lbl->setFixedSize(48, 48);
    icon_lbl->setAlignment(Qt::AlignCenter);
    left->addWidget(icon_lbl, 0, Qt::AlignHCenter);
    left->addSpacing(form == OobeForm::Phone ? 12 : (form == OobeForm::Tablet ? 18 : 24));

    auto* title_lbl = new QLabel(left_host);
    title_lbl->setFont(oobe_font(form == OobeForm::Phone ? 24 : 30, QFont::DemiBold, -0.6));
    title_lbl->setAlignment(Qt::AlignCenter);
    title_lbl->setWordWrap(true);
    title_lbl->setFixedWidth(form == OobeForm::Desktop ? 400 : qMin(300, oobe_content_width()));
    title_lbl->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Minimum);
    set_wrapped_label_text(title_lbl, prompt_text);
    if (out_prompt) *out_prompt = title_lbl;
    left->addWidget(title_lbl, 0, Qt::AlignHCenter);

    QLabel* sub_lbl = nullptr;
    if (!sub_caption.isEmpty() || out_sub != nullptr) {
        left->addSpacing(12);
        sub_lbl = new QLabel(sub_caption, left_host);
        sub_lbl->setFont(oobe_font(15, QFont::Normal));
        sub_lbl->setAlignment(Qt::AlignCenter);
        sub_lbl->setWordWrap(true);
        sub_lbl->setFixedWidth(qMin(340, oobe_content_width()));
        sub_lbl->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Minimum);
        sub_lbl->setVisible(!sub_caption.isEmpty());
        left->addWidget(sub_lbl, 0, Qt::AlignHCenter);
        if (out_sub) *out_sub = sub_lbl;
    }
    if (form != OobeForm::Phone) left->addStretch(51);

    auto sync_colors = [icon_lbl, icon_name, title_lbl, sub_lbl]() {
        const auto& t = FinnThemeManager::instance().tokens();
        icon_lbl->setPixmap(FinnThemeManager::instance().iconPixmap(
            icon_name, QSize(48, 48), t.ink, icon_lbl->devicePixelRatioF()));
        QPalette p1 = title_lbl->palette();
        p1.setColor(QPalette::WindowText, t.ink);
        title_lbl->setPalette(p1);
        if (sub_lbl) {
            QPalette p2 = sub_lbl->palette();
            p2.setColor(QPalette::WindowText, t.dim);
            sub_lbl->setPalette(p2);
        }
    };
    QObject::connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                     page, sync_colors);
    sync_colors();

    auto* right_host = new QWidget(page);
    auto* right_col = new QVBoxLayout(right_host);
    const int right_top = form == OobeForm::Desktop ? 195 : form == OobeForm::Tablet ? 80 : 0;
    if (placement == ListPlacement::Centered)
        right_col->setContentsMargins(0, 16, 0, 16);
    else
        right_col->setContentsMargins(0, right_top, 0, form == OobeForm::Phone ? 12 : 64);
    right_col->setSpacing(0);
    right_column->setParent(right_host);
    right_col->addWidget(right_column, 1, Qt::AlignHCenter);

    if (form == OobeForm::Phone) {
        row->addWidget(left_host, 0, Qt::AlignHCenter);
        row->addWidget(right_host, 1);
    } else {
        row->addWidget(left_host, 1);
        row->addWidget(right_host, 1, Qt::AlignHCenter);
    }
    main_col->addLayout(row, 1);
    return page;
}

class RecoveryWindow final : public FinnLayerWindow {
    Q_OBJECT
public:
    enum Page {
        PageHub = 0,
        PageInstallMode = 1,
        PageInstallTarget = 2,
        PageInstallReview = 3,
        PageInstallProgress = 4,
        PageComplete = 5,
        PageDiskUtility = 6,
        PageBootRepair = 7,
        PageLogs = 8,
        PageKeyboard = 9,
        PageNetwork = 10,
    };

    explicit RecoveryWindow(bool signed_live = owner_signed_live(),
                            QString installer = QString::fromUtf8(finn::kFinnInstallBin))
        : FinnLayerWindow(Layer::Overlay, QStringLiteral("recovery-mode")), installer_(std::move(installer)) {
        setAnchors(AnchorTop | AnchorBottom | AnchorLeft | AnchorRight);
        setExclusiveZone(-1);
        setKeyboardMode(KeyboardMode::Exclusive);
        setAccessibleName(tr("FinnOS Recovery Mode"));
        auto& services = finn::sys::FinnDesktopServices::instance();
        connect(&services, &finn::sys::FinnDesktopServices::stateUpdated,
                this, &RecoveryWindow::showNetwork);
        connect(&services, &finn::sys::FinnDesktopServices::wifiConnectFinished, this,
                [this](bool, const QString&, const QString& message) {
                    net_message_ = message;
                    if (net_status_lbl_) net_status_lbl_->setText(message);
                });

        host_env_.owner_signed_live = signed_live;
        host_env_.firmware = detect_firmware_mode();
        host_env_.image = discover_offline_image();
        disks_ = probe_system_disks();
        detected_oses_ = detect_oses(disks_);
        selected_disk_idx_ = first_installable_disk_index(disks_);
        du_selected_disk_ = selected_disk_idx_;
        world_kb_layouts_ = load_world_keyboard_layouts();
        // Keep the initial US layout and its variants together, then order by the names on screen.
        QCollator collator;
        std::stable_sort(world_kb_layouts_.begin(), world_kb_layouts_.end(),
                         [&collator](const auto& a, const auto& b) {
            const bool us = a.xkb_layout == QLatin1String("us");
            if (us != (b.xkb_layout == QLatin1String("us"))) return us;
            return !us && collator.compare(keyboard_name(a), keyboard_name(b)) < 0;
        });
        xkb_filter_ = new LiveXkbKeymapFilter(this);
        if (auto* core = QCoreApplication::instance()) {
            core->installEventFilter(xkb_filter_);
        }

        auto* terminal_shortcut = new QShortcut(QKeySequence(QStringLiteral("Ctrl+Alt+T")), this);
        connect(terminal_shortcut, &QShortcut::activated, this, &RecoveryWindow::toggleTerminalWindow);
        auto* keyboard_shortcut = new QShortcut(QKeySequence(QStringLiteral("Ctrl+Alt+K")), this);
        connect(keyboard_shortcut, &QShortcut::activated, this, [this] {
            if (stack_->currentIndex() == PageHub && (!terminal_win_ || !terminal_win_->isVisible()))
                goTo(PageKeyboard);
        });

        selected_mode_ = defaultInstallMode();
        create_recovery_part_ = !signed_live;
        // Legacy BIOS machines boot from an MBR table; UEFI machines use GPT.
        if (host_env_.firmware == FirmwareMode::LegacyBios) {
            preferred_table_ = PartitionTableKind::MBR;
        }

        auto* root = new QVBoxLayout(this);
        root->setContentsMargins(0, 0, 0, 0);
        root->setSpacing(0);

        stack_ = new FinnPageStack(this);
        stack_->setAnimatedTransitions(false);
        stack_->addWidget(buildHubPage());              // 0
        stack_->addWidget(buildInstallModePage());      // 1
        stack_->addWidget(buildInstallTargetPage());    // 2
        stack_->addWidget(buildInstallReviewPage());    // 3
        stack_->addWidget(buildInstallProgressPage());  // 4
        stack_->addWidget(buildCompletePage());         // 5
        stack_->addWidget(buildDiskUtilityPage());      // 6
        stack_->addWidget(buildBootRepairPage());       // 7
        stack_->addWidget(buildLogsPage());             // 8
        stack_->addWidget(buildKeyboardPage());         // 9
        stack_->addWidget(buildNetworkPage());          // 10
        root->addWidget(stack_, 1);

        // Exact OOBE stationary Back/Next circular navigation bar.
        shared_nav_box_ = new QWidget(this);
        shared_nav_box_->setFixedSize(132, 56);
        auto* nav_row = new QHBoxLayout(shared_nav_box_);
        nav_row->setContentsMargins(0, 0, 0, 0);
        nav_row->setSpacing(20);
        nav_back_ = new OobeCircleNavButton(true, false, shared_nav_box_);
        nav_next_ = new OobeCircleNavButton(false, true, shared_nav_box_);
        connect(nav_back_, &QAbstractButton::clicked, this, &RecoveryWindow::goBack);
        connect(nav_next_, &QAbstractButton::clicked, this, &RecoveryWindow::goNext);
        nav_row->addWidget(nav_back_);
        nav_row->addWidget(nav_next_);
        shared_nav_box_->raise();

        const QString plat = QGuiApplication::platformName();
        if (plat == QLatin1String("linuxfb") || plat == QLatin1String("eglfs")) {
            setCursor(Qt::BlankCursor);
            pointer_overlay_ = new FinnPointerOverlay(this);
            pointer_overlay_->show();
            pointer_overlay_->raise();
        }

        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
                this, qOverload<>(&QWidget::update));
        updateChrome();
        positionChrome();
    }

    void openPage(const QString& page) {
        const QString p = page.trimmed().toLower();
        if (p == QLatin1String("install")) {
            goTo(PageInstallMode, false);
        } else if (p == QLatin1String("target") || p == QLatin1String("drive")) {
            refreshTargets();
            goTo(PageInstallTarget, false);
        } else if (p == QLatin1String("review")) {
            refreshReview();
            goTo(PageInstallReview, false);
        } else if (p == QLatin1String("complete")) {
            showInstallResult();
            goTo(PageComplete, false);
        } else if (!host_env_.owner_signed_live && p == QLatin1String("reinstall")) {
            selected_mode_ = InstallMode::ReinstallPreserveData;
            refreshTargets();
            goTo(PageInstallTarget, false);
        } else if (p == QLatin1String("disk") || p == QLatin1String("disks") || p == QLatin1String("partition")) {
            du_return_to_target_ = false;
            refreshDiskUtility();
            goTo(PageDiskUtility, false);
        } else if (!host_env_.owner_signed_live &&
                   (p == QLatin1String("boot") || p == QLatin1String("bootloader"))) {
            goTo(PageBootRepair, false);
        } else if (p == QLatin1String("logs") || p == QLatin1String("info")) {
            refreshLogs();
            goTo(PageLogs, false);
        } else if (p == QLatin1String("keyboard") || p == QLatin1String("kb")) {
            goTo(PageKeyboard, false);
        } else if (p == QLatin1String("network") || p == QLatin1String("wifi")) {
            refreshNetwork();
            goTo(PageNetwork, false);
        } else {
            goTo(PageHub, false);
        }
    }

    void openTerminalOverlay() {
        if (!terminal_win_ || !terminal_win_->isVisible()) toggleTerminalWindow();
    }

protected:
    void paintEvent(QPaintEvent*) override {
        const auto& t = FinnThemeManager::instance().tokens();
        QPainter p(this);
        p.fillRect(rect(), t.bone);
    }

    void resizeEvent(QResizeEvent* e) override {
        FinnLayerWindow::resizeEvent(e);
        positionChrome();
    }

    void keyPressEvent(QKeyEvent* e) override {
        if (e->key() == Qt::Key_Escape) {
            if (terminal_win_ && terminal_win_->isVisible()) { terminal_win_->hide(); return; }
            if (stack_->currentIndex() != PageHub) goBack();
            return;
        }
        if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter) {
            if (terminal_win_ && terminal_win_->isVisible()) {
                FinnLayerWindow::keyPressEvent(e);
                return;
            }
            if (e->isAutoRepeat() || stack_->currentIndex() == PageInstallReview) return;
            if (nav_next_->isVisible() && nav_next_->isEnabled()) goNext();
            return;
        }
        FinnLayerWindow::keyPressEvent(e);
    }

private:
    static bool is_dual_boot_mode(InstallMode mode) {
        return mode == InstallMode::DualBootResize ||
               mode == InstallMode::DualBootFreeSpace;
    }

    InstallMode defaultInstallMode() const {
        // Rollback needs two system copies. On flash storage default to one.
        const int index = writableDiskAt(selected_disk_idx_) ? selected_disk_idx_ : first_installable_disk_index(disks_);
        if (host_env_.owner_signed_live || (index >= 0 && is_low_storage_tier(disks_[static_cast<std::size_t>(index)]))) {
            return InstallMode::CleanErase;
        }
        return InstallMode::CleanEraseAB;
    }

    bool modeSelected(int row) const {
        if (row == 0) return selected_mode_ == InstallMode::CleanEraseAB;
        if (row == 1) return is_dual_boot_mode(selected_mode_);
        return selected_mode_ == InstallMode::CleanErase;
    }

    void showInstallResult() {
        if (selected_mode_ == InstallMode::RepairBootloader) {
            complete_title_->setText(tr("Startup repaired"));
            complete_sub_->setText(tr("Remove the recovery media and restart to check the repaired system."));
        } else {
            complete_title_->setText(tr("FinnOS is installed"));
            complete_sub_->setText(selected_mode_ == InstallMode::ReinstallPreserveData
                ? tr("Remove the installation media and restart to sign in.")
                : tr("Remove installation media and restart. First-time setup will greet you on boot."));
        }
        complete_sub_->setMinimumHeight(complete_sub_->heightForWidth(complete_sub_->width()));
    }

    void refreshModeRows() {
        for (int j = 0; j < static_cast<int>(mode_rows_.size()); ++j) {
            mode_rows_[static_cast<std::size_t>(j)]->setSelected(modeSelected(j));
        }
    }

    InstallMode chooseDefaultDualBootMode() const {
        if (!disks_.empty() && selected_disk_idx_ >= 0 &&
            selected_disk_idx_ < static_cast<int>(disks_.size())) {
            const auto& d = disks_[static_cast<std::size_t>(selected_disk_idx_)];
            if (find_best_free_region(d) != nullptr) return InstallMode::DualBootFreeSpace;
            if (find_best_shrinkable_partition(d) != nullptr) return InstallMode::DualBootResize;
        }
        return InstallMode::DualBootResize;
    }

    void positionChrome() {
        const int bottom = oobe_form() == OobeForm::Phone ? 24 : std::clamp(height() - 687, 24, 145);
        if (shared_nav_box_) {
            const int y = std::max(16, height() - bottom - shared_nav_box_->height());
            const int x = (width() - shared_nav_box_->width()) / 2;
            shared_nav_box_->move(x, y);
            shared_nav_box_->raise();
        }
        if (terminal_win_ && terminal_win_->isVisible()) terminal_win_->raise();
        if (pointer_overlay_) pointer_overlay_->raise();
    }

    void toggleTerminalWindow() {
        if (!terminal_win_) terminal_win_ = new RecoveryTerminalWindow(this);
        if (terminal_win_->isVisible()) {
            terminal_win_->hide();
        } else {
            terminal_win_->move(std::max(24, (width() - terminal_win_->width()) / 2),
                                std::max(24, (height() - terminal_win_->height()) / 2));
            terminal_win_->show();
            terminal_win_->raise();
            if (pointer_overlay_) pointer_overlay_->raise();
            terminal_win_->focusTerminal();
        }
    }

    void applyKeyboardLayout(int idx) {
        if (idx < 0 || idx >= static_cast<int>(world_kb_layouts_.size())) return;
        const auto& kb = world_kb_layouts_[static_cast<std::size_t>(idx)];
        if (!xkb_filter_->setLayout(kb.xkb_layout, kb.xkb_variant)) {
            kb_status_->setText(tr("Could not load %1. Your layout is unchanged.").arg(keyboard_name(kb)));
            return;
        }
        kb_idx_ = idx;
        keyboard_selected_ = true;
        kb_status_->setText(tr("Active layout · %1").arg(keyboard_name(kb)));
        for (const auto& pair : kb_rows_) pair.second->setSelected(pair.first == idx);
        const auto platform = QGuiApplication::platformName();
        if (platform == QLatin1String("linuxfb") || platform == QLatin1String("eglfs")) {
            QProcess::startDetached(QStringLiteral("loadkeys"), {kb.loadkeys_name});
        }
    }

    void goTo(Page p, bool animate = true) {
        const int idx = static_cast<int>(p);
        const int prev = stack_->currentIndex();
        if (prev == idx) { updateChrome(); return; }

        page_motion_.stop();
        if (auto* old = stack_->currentWidget()) old->move(0, 0);
        stack_->setCurrentIndex(idx);
        if (p == PageKeyboard) {
            kb_search_->setFocus(Qt::OtherFocusReason);
            kb_search_->selectAll();
        }
        updateChrome();
        auto* page = stack_->currentWidget();
        page->move(0, 0);
        if (!animate || !isVisible() || FinnThemeManager::instance().reducedMotion()) return;

        // Animate the live page so input and progress remain current on linuxfb.
        page_motion_.setTargetObject(page);
        page_motion_.setPropertyName("pos");
        page_motion_.setDuration(motion::surface_close_ms);
        page_motion_.setEasingCurve(QEasingCurve::OutCubic);
        page_motion_.setStartValue(QPoint(idx > prev ? 16 : -16, 0));
        page_motion_.setEndValue(QPoint());
        page_motion_.start();
    }

    bool writableDiskAt(int i) const {
        return i >= 0 && static_cast<std::size_t>(i) < disks_.size() &&
               writable_disk(disks_[static_cast<std::size_t>(i)]);
    }

    bool needsConfirmation() const {
        return selected_mode_ == InstallMode::CleanErase || selected_mode_ == InstallMode::CleanEraseAB ||
               selected_mode_ == InstallMode::TargetPartition || selected_mode_ == InstallMode::RepairBootloader;
    }

    void updateChrome() {
        if (!nav_back_ || !nav_next_ || !shared_nav_box_) return;
        const int idx = stack_->currentIndex();
        const bool is_hub = (idx == PageHub);
        const bool is_prog = (idx == PageInstallProgress);
        const bool is_done = (idx == PageComplete);
        const bool can_navigate = (!is_prog || install_failed_) && !is_done;
        shared_nav_box_->setVisible(can_navigate);
        nav_back_->setVisible(!is_hub && can_navigate);
        nav_next_->setVisible(!is_prog && !is_done && idx != PageDiskUtility &&
                              idx != PageLogs && idx != PageKeyboard && idx != PageNetwork);
        if (idx == PageInstallTarget) {
            nav_next_->setEnabled(writableDiskAt(selected_disk_idx_));
        } else if (idx == PageInstallReview) {
            nav_next_->setEnabled(current_plan_.valid && (!needsConfirmation() || destructive_confirmed_));
        } else {
            nav_next_->setEnabled(true);
        }
        positionChrome();
    }

    void goBack() {
        const int idx = stack_->currentIndex();
        if (idx == PageDiskUtility && du_busy_) return;
        if (idx == PageInstallProgress && !install_failed_) return;
        if (idx == PageKeyboard || idx == PageNetwork) { goTo(PageHub); return; }
        if (idx == PageDiskUtility && du_return_to_target_) {
            du_return_to_target_ = false;
            ensureDisksFresh();
            refreshTargets();
            goTo(PageInstallTarget);
            return;
        }
        if (idx == PageInstallMode || idx == PageDiskUtility || idx == PageBootRepair ||
            idx == PageLogs || idx == PageInstallProgress || idx == PageComplete) {
            goTo(PageHub);
        } else if (idx == PageInstallTarget) {
            if (selected_mode_ == InstallMode::RepairBootloader) goTo(PageBootRepair);
            else goTo(selected_mode_ == InstallMode::ReinstallPreserveData ? PageHub : PageInstallMode);
        } else if (idx == PageInstallReview) {
            if (!current_plan_.valid) refreshTargets();
            goTo(PageInstallTarget);
        }
    }

    void goNext() {
        const int idx = stack_->currentIndex();
        if (idx == PageHub) {
            if (open_hub_choice_) open_hub_choice_();
        } else if (idx == PageInstallMode) {
            ensureDisksFresh();
            refreshTargets();
            goTo(PageInstallTarget);
        } else if (idx == PageInstallTarget) {
            refreshReview();
            goTo(PageInstallReview);
        } else if (idx == PageInstallReview) {
            startInstall();
        } else if (idx == PageBootRepair) {
            runBootRepair();
        }
    }

    // ── Page 0: Recovery Hub ─────────────────────────────────────────────────
    QWidget* buildHubPage() {
        auto* list = new OobeProgressiveList();
        auto* page = create_oobe_split_page(QStringLiteral("boot-mark"),
                                            tr("FinnOS Recovery"), {}, list,
                                            nullptr, nullptr, ListPlacement::Centered);
        list->listLayout()->addStretch();
        auto add = [&](QString name, QString detail, std::function<void()> open) {
            const bool first = !open_hub_choice_;
            auto* row = new OobeOptionRow(name, first, list->hostWidget());
            row->setAccessibleDescription(detail);
            list->listLayout()->addWidget(row);
            auto select = [this, list, row, open] {
                for (auto* item : list->hostWidget()->findChildren<OobeOptionRow*>())
                    item->setSelected(item == row);
                open_hub_choice_ = open;
            };
            connect(row, &OobeOptionRow::clicked, this, select);
            if (first) select();
        };
        add(tr("Install FinnOS"), host_env_.owner_signed_live
                ? tr("Erase a drive and install one owner-signed system.")
                : tr("Install on a drive or alongside another system."), [this] {
            if (selected_mode_ == InstallMode::ReinstallPreserveData || selected_mode_ == InstallMode::RepairBootloader) {
                selected_mode_ = defaultInstallMode();
                refreshModeRows();
            }
            goTo(PageInstallMode);
        });
        if (!host_env_.owner_signed_live) {
            add(tr("Reinstall FinnOS"), tr("Replace the system and keep your data."), [this] {
                selected_mode_ = InstallMode::ReinstallPreserveData;
                ensureDisksFresh();
                refreshTargets();
                goTo(PageInstallTarget);
            });
        }
        add(tr("Disk Utility"), tr("Inspect drives and manage partitions."), [this] {
            du_return_to_target_ = false;
            ensureDisksFresh();
            refreshDiskUtility();
            goTo(PageDiskUtility);
        });
        if (!host_env_.owner_signed_live) {
            add(tr("Repair Startup"), tr("Repair the bootloader on an installed system."),
                [this] { goTo(PageBootRepair); });
        }
        add(tr("System Logs"), tr("Read diagnostics or verify the installation image."), [this] {
            goTo(PageLogs);
            refreshLogs();
        });
        list->listLayout()->addSpacing(10);
        add(tr("Terminal"), tr("Open a command prompt."), [this] { toggleTerminalWindow(); });
        add(tr("Network"), tr("View connections and join Wi-Fi."), [this] {
            refreshNetwork();
            goTo(PageNetwork);
        });
        add(tr("Keyboard"), tr("Choose a keyboard layout."), [this] { goTo(PageKeyboard); });
        list->listLayout()->addSpacing(10);
        add(tr("Restart"), tr("Restart this computer."), [] {
            QProcess::startDetached(QStringLiteral("systemctl"), {QStringLiteral("reboot")});
        });
        add(tr("Shut Down"), tr("Turn off this computer."), [] {
            QProcess::startDetached(QStringLiteral("systemctl"), {QStringLiteral("poweroff")});
        });
        list->listLayout()->addStretch();
        return page;
    }

    // ── Page 1: Install Mode ─────────────────────────────────────────────────
    QWidget* buildInstallModePage() {
        auto* prog_list = new OobeProgressiveList();
        const QString opts[] = { tr("Erase disk · A/B rollback"), tr("Multi boot"), tr("Erase disk · Single system") };
        if (host_env_.owner_signed_live) {
            prog_list->listLayout()->addWidget(
                new OobeOptionRow(opts[2], true, prog_list->hostWidget()));
            prog_list->listLayout()->addStretch(1);
            return create_oobe_split_page(QStringLiteral("download"),
                tr("Secure Boot installation"),
                tr("This USB supports one system on a GPT disk. Installation erases the entire drive, including Windows. Keep the USB for Recovery."),
                prog_list);
        }
        for (int i = 0; i < 3; ++i) {
            const bool selected = modeSelected(i);
            auto* row = new OobeOptionRow(opts[i],
                                          selected, prog_list->hostWidget());
            connect(row, &OobeOptionRow::clicked, this, [this, i]() {
                selected_mode_ = i == 0 ? InstallMode::CleanEraseAB
                               : i == 1 ? chooseDefaultDualBootMode() : InstallMode::CleanErase;
                refreshModeRows();
            });
            mode_rows_.push_back(row);
            prog_list->listLayout()->addWidget(row);
        }
        prog_list->listLayout()->addStretch(1);

        return create_oobe_split_page(QStringLiteral("download"),
                                      tr("How should we install?"),
                                      tr("A/B splits space between two systems and data. Single system gives more space to files without A/B rollback."),
                                      prog_list);
    }

    // ── Page 2: Pick Drive / Partition + Dual-Boot Controls ──────────────────
    QWidget* buildInstallTargetPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 6, 0);
        col->setSpacing(10);

        target_list_host_ = new QWidget(host);
        target_list_lay_ = new QVBoxLayout(target_list_host_);
        target_list_lay_->setContentsMargins(0, 0, 0, 0);
        target_list_lay_->setSpacing(8);
        col->addWidget(target_list_host_);

        target_bar_ = new SlimPartitionBar(host);
        col->addWidget(target_bar_);

        // Erase options: the table follows the firmware automatically (GPT on
        // UEFI, MBR on Legacy BIOS), so only the offline Recovery copy is a choice.
        clean_opts_host_ = new QWidget(host);
        auto* cl = new QVBoxLayout(clean_opts_host_);
        cl->setContentsMargins(0, 4, 0, 0);
        cl->setSpacing(6);
        recovery_part_toggle_row_ = new OobeToggleRow(tr("Save offline Recovery partition"),
                                                       create_recovery_part_, clean_opts_host_);
        connect(recovery_part_toggle_row_, &OobeToggleRow::toggled, this, [this](bool on) {
            create_recovery_part_ = on;
        });
        cl->addWidget(recovery_part_toggle_row_);
        clean_opts_host_->setVisible(false);
        col->addWidget(clean_opts_host_);

        // Dual-Boot Resize slider controls
        resize_host_ = new QWidget(host);
        auto* rl = new QVBoxLayout(resize_host_);
        rl->setContentsMargins(2, 6, 2, 0);
        rl->setSpacing(6);
        resize_label_ = new QLabel(resize_host_);
        resize_label_->setFont(oobe_font(13, QFont::Normal));
        resize_label_->setWordWrap(true);
        resize_slider_ = new QSlider(Qt::Horizontal, resize_host_);
        resize_slider_->setRange(14, 200);
        resize_slider_->setValue(40);
        connect(resize_slider_, &QSlider::valueChanged, this, [this](int gb) {
            resize_gib_ = gb;
            updateResizeLabel();
        });
        rl->addWidget(resize_label_);
        rl->addWidget(resize_slider_);
        resize_host_->setVisible(false);
        col->addWidget(resize_host_);

        target_note_lbl_ = new QLabel(host);
        target_note_lbl_->setFont(oobe_font(12, QFont::Normal));
        target_note_lbl_->setWordWrap(true);
        target_note_lbl_->setVisible(false);
        col->addWidget(target_note_lbl_);

        auto* edit_parts = new QuietLink(tr("Partition drive..."), false, host);
        connect(edit_parts, &QAbstractButton::clicked, this, [this]() {
            du_return_to_target_ = true;
            du_selected_disk_ = selected_disk_idx_;
            refreshDiskUtility();
            goTo(PageDiskUtility);
        });
        col->addWidget(edit_parts, 0, Qt::AlignLeft);
        col->addStretch(1);

        refreshTargets();
        return create_oobe_split_page(QStringLiteral("hard-drive"),
                                      tr("Pick a drive"),
                                      {}, host, &target_sub_lbl_);
    }

    void updateResizeLabel() {
        if (!writableDiskAt(selected_disk_idx_) || !resize_label_) return;
        const auto& d = disks_[static_cast<std::size_t>(selected_disk_idx_)];
        const PartitionInfo* best = find_best_shrinkable_partition(d);
        if (!best) return;
        const std::uint64_t kGiB = 1024ULL * 1024ULL * 1024ULL;
        const std::uint64_t freed = static_cast<std::uint64_t>(resize_gib_) * kGiB;
        const std::uint64_t kept = (best->size_bytes > freed) ? (best->size_bytes - freed) : best->min_size_bytes;
        resize_label_->setText(
            tr("Shrink %1: keep %2, give %3 GiB to FinnOS")
                .arg(QString::fromStdString(best->path),
                     QString::fromStdString(format_bytes(kept)))
                .arg(resize_gib_));
    }

    void refreshTargets() {
        if (!target_list_lay_) return;
        while (QLayoutItem* it = target_list_lay_->takeAt(0)) {
            if (it->widget()) it->widget()->deleteLater();
            delete it;
        }
        target_rows_.clear();
        target_part_paths_.clear();
        selected_partition_path_.clear();
        target_bar_->hide();
        target_note_lbl_->hide();

        if (disks_.empty()) {
            selected_disk_idx_ = -1;
            auto* empty = new QLabel(tr("No internal drives found."), target_list_host_);
            empty->setFont(oobe_font(15, QFont::Normal));
            target_list_lay_->addWidget(empty);
            resize_host_->setVisible(false);
            clean_opts_host_->setVisible(false);
            updateChrome();
            return;
        }

        const bool installed = selected_mode_ == InstallMode::ReinstallPreserveData ||
                               selected_mode_ == InstallMode::RepairBootloader;
        const bool pick_partition = selected_mode_ == InstallMode::TargetPartition || installed;
        if (target_sub_lbl_) {
            target_sub_lbl_->setText(installed ? tr("Select the FinnOS root partition.") : QString());
            target_sub_lbl_->setVisible(installed);
        }

        if (pick_partition) {
            selected_disk_idx_ = -1;
            int row_idx = 0;
            for (int di = 0; di < static_cast<int>(disks_.size()); ++di) {
                const auto& d = disks_[static_cast<std::size_t>(di)];
                if (!writable_disk(d)) continue;
                for (const auto& part : d.partitions) {
                    if (part.is_esp || part.is_bios_boot || part.is_extended || part.is_recovery_part ||
                        part.is_ab_partition || part.read_only || !part.mountpoint.empty()) continue;
                    if (installed && part.fstype != "ext4" && part.fstype != "btrfs") continue;
                    const int idx = row_idx++;
                    const QString lbl = QString::fromStdString(part.path + "  " + format_bytes(part.size_bytes) +
                        (part.fstype.empty() ? "  (raw)" : "  " + part.fstype) + "  " + part.label);
                    const bool selected = idx == 0 && selected_mode_ != InstallMode::RepairBootloader;
                    auto* row = new OobeOptionRow(lbl, selected, target_list_host_);
                    const std::string ppath = part.path;
                    connect(row, &OobeOptionRow::clicked, this, [this, idx, di, ppath]() {
                        selected_disk_idx_ = di;
                        selected_partition_path_ = ppath;
                        for (int j = 0; j < static_cast<int>(target_rows_.size()); ++j) {
                            target_rows_[static_cast<std::size_t>(j)]->setSelected(j == idx);
                        }
                        syncTargetDetails();
                        updateChrome();
                    });
                    if (selected) { selected_disk_idx_ = di; selected_partition_path_ = ppath; }
                    target_part_paths_.push_back(ppath);
                    target_rows_.push_back(row);
                    target_list_lay_->addWidget(row);
                }
            }
            if (target_rows_.empty()) {
                auto* empty = new QLabel(
                    installed ? tr("No unmounted ext4 or Btrfs root partitions found.")
                              : tr("No eligible partitions found. Check the drive in Disk Utility."),
                    target_list_host_);
                empty->setFont(oobe_font(14, QFont::Normal));
                empty->setWordWrap(true);
                target_list_lay_->addWidget(empty);
            }
        } else {
            if (!writableDiskAt(selected_disk_idx_)) {
                selected_disk_idx_ = first_installable_disk_index(disks_);
            }
            for (int i = 0; i < static_cast<int>(disks_.size()); ++i) {
                const auto& d = disks_[static_cast<std::size_t>(i)];
                auto* row = new OobeOptionRow(drive_label(d), i == selected_disk_idx_, target_list_host_);
                row->setEnabled(writable_disk(d));
                connect(row, &OobeOptionRow::clicked, this, [this, i]() {
                    selected_disk_idx_ = i;
                    for (int j = 0; j < static_cast<int>(target_rows_.size()); ++j) {
                        target_rows_[static_cast<std::size_t>(j)]->setSelected(j == i);
                    }
                    syncTargetDetails();
                    updateChrome();
                });
                target_rows_.push_back(row);
                target_list_lay_->addWidget(row);
            }
        }
        syncTargetDetails();
        updateChrome();
    }

    void syncTargetDetails() {
        if (!writableDiskAt(selected_disk_idx_)) {
            clean_opts_host_->hide();
            resize_host_->hide();
            return;
        }
        const auto& d = disks_[static_cast<std::size_t>(selected_disk_idx_)];
        target_bar_->setDisk(d);
        target_bar_->show();

        const bool is_clean = (selected_mode_ == InstallMode::CleanErase ||
                               selected_mode_ == InstallMode::CleanEraseAB);
        const bool is_dual_resize = (selected_mode_ == InstallMode::DualBootResize);
        const bool is_dual_free = (selected_mode_ == InstallMode::DualBootFreeSpace);

        clean_opts_host_->setVisible(is_clean && !host_env_.owner_signed_live);
        if (recovery_part_toggle_row_) {
            const bool can_rec = !host_env_.owner_signed_live &&
                (d.size_bytes == 0 || d.size_bytes >= 24ULL * 1024ULL * 1024ULL * 1024ULL);
            recovery_part_toggle_row_->setEnabled(can_rec);
            if (!can_rec) {
                recovery_part_toggle_row_->toggle()->setChecked(false);
                create_recovery_part_ = false;
            }
        }

        resize_host_->setVisible(is_dual_resize);
        if (is_dual_resize) {
            const PartitionInfo* best = find_best_shrinkable_partition(d);
            if (!best) {
                resize_slider_->setEnabled(false);
                resize_label_->setText(
                    tr("No shrinkable NTFS/ext4/btrfs partition on %1. For macOS APFS, shrink in macOS Disk Utility and pick 'Use free space'.")
                        .arg(QString::fromStdString(d.path)));
            } else {
                constexpr std::uint64_t kGiB = 1024ULL * 1024ULL * 1024ULL;
                const int min_free_gb = is_low_storage_tier(d) ? 8
                    : (host_env_.firmware == FirmwareMode::UEFI && d.esp_partition_path.empty()) ? 13 : 12;
                const int max_free_gb = static_cast<int>((best->size_bytes - best->min_size_bytes) / kGiB);
                const int hi = std::max(min_free_gb, max_free_gb);
                resize_slider_->setEnabled(true);
                resize_slider_->setRange(min_free_gb, hi);
                resize_gib_ = std::clamp(resize_gib_, min_free_gb, hi);
                resize_slider_->setValue(resize_gib_);
                updateResizeLabel();
            }
        }

        // Show automatic EFI / BIOS / Free Space status honestly right on the target screen.
        QStringList notes;
        if (is_dual_free) {
            if (const FreeRegion* gap = find_best_free_region(d, minimum_install_bytes(d))) {
                notes << tr("Found %1 of unallocated space on %2.")
                             .arg(QString::fromStdString(format_bytes(gap->size_bytes)),
                                  QString::fromStdString(d.path));
            } else {
                notes << (is_low_storage_tier(d)
                    ? tr("No unallocated space >= 8 GB on %1.").arg(QString::fromStdString(d.path))
                    : tr("No unallocated space >= 12 GiB on %1.").arg(QString::fromStdString(d.path)));
            }
        }
        if (host_env_.owner_signed_live) {
            notes << tr("The signed installer uses a 1 GiB EFI partition and a single system.");
        } else if (is_low_storage_tier(d) && is_clean) {
            notes << (selected_mode_ == InstallMode::CleanEraseAB
                ? tr("This drive is eMMC, SD, or USB flash. A/B rollback keeps two system copies.")
                : tr("This drive is eMMC, SD, or USB flash. FinnOS uses a 256 MiB EFI partition and one system copy."));
        }
        if (!is_clean && host_env_.firmware == FirmwareMode::UEFI && d.esp_partition_path.empty()) {
            notes << (is_low_storage_tier(d)
                ? tr("No EFI partition on this drive — Recovery Mode will generate a 256 MiB FAT32 EFI partition automatically.")
                : tr("No EFI partition on this drive — Recovery Mode will generate a 512 MiB FAT32 EFI partition automatically."));
        } else if (!is_clean && host_env_.firmware == FirmwareMode::LegacyBios &&
                   d.table_kind == PartitionTableKind::GPT && !d.has_bios_boot) {
            notes << tr("GPT drive lacks a BIOS Boot partition — Recovery Mode will generate one automatically.");
        }
        if (target_note_lbl_) {
            const QString txt = notes.join(QLatin1Char(' '));
            target_note_lbl_->setText(txt);
            target_note_lbl_->setVisible(!txt.isEmpty());
            const auto& t = FinnThemeManager::instance().tokens();
            QPalette pal = target_note_lbl_->palette();
            pal.setColor(QPalette::WindowText, t.dim);
            target_note_lbl_->setPalette(pal);
        }
    }

    // ── Page 3: Review & Explicit Destructive Confirmation ───────────────────
    QWidget* buildInstallReviewPage() {
        review_list_ = new OobeProgressiveList();
        auto* host = review_list_->hostWidget();
        auto* col = review_list_->listLayout();
        col->setSpacing(12);

        review_label_ = new QLabel(host);
        review_label_->setFixedWidth(oobe_content_width());
        review_label_->setTextFormat(Qt::PlainText);
        review_label_->setFont(oobe_font(14, QFont::Normal));
        review_label_->setWordWrap(true);
        col->addWidget(review_label_);

        review_confirm_host_ = new QWidget(host);
        review_confirm_lay_ = new QVBoxLayout(review_confirm_host_);
        review_confirm_lay_->setContentsMargins(0, 6, 0, 0);
        review_confirm_lay_->setSpacing(4);
        col->addWidget(review_confirm_host_);

        col->addStretch(1);
        return create_oobe_split_page(QStringLiteral("shield"),
                                      tr("Review changes"),
                                      tr("Review carefully before proceeding."),
                                      review_list_);
    }

    void showReviewText(const QString& text) {
        // Keep every warning above the confirmation, even at large text scales.
        review_label_->setText(text);
        review_label_->setMinimumHeight(review_label_->heightForWidth(review_label_->width()));
        review_list_->scrollToTop();
    }

    InstallRequest buildCurrentRequest() const {
        InstallRequest req;
        req.mode = selected_mode_;
        req.preferred_table = preferred_table_;
        req.create_recovery_partition = create_recovery_part_;
        req.offline_only = true;
        req.confirmed = true;
        if (!disks_.empty() && selected_disk_idx_ >= 0 &&
            selected_disk_idx_ < static_cast<int>(disks_.size())) {
            const auto& d = disks_[static_cast<std::size_t>(selected_disk_idx_)];
            req.target_disk = d.path;
            req.esp_partition = d.esp_partition_path;
            if (req.mode == InstallMode::DualBootResize) {
                if (const PartitionInfo* best = find_best_shrinkable_partition(d)) {
                    req.resize_partition = best->path;
                    constexpr std::uint64_t kGiB = 1024ULL * 1024ULL * 1024ULL;
                    const std::uint64_t want = static_cast<std::uint64_t>(resize_gib_) * kGiB;
                    const std::uint64_t new_bytes =
                        (best->size_bytes > want && (best->size_bytes - want) >= best->min_size_bytes)
                            ? (best->size_bytes - want)
                            : best->min_size_bytes;
                    req.resize_new_size_mb = new_bytes / (1024ULL * 1024ULL);
                }
            } else if (req.mode == InstallMode::TargetPartition ||
                       req.mode == InstallMode::ReinstallPreserveData || req.mode == InstallMode::RepairBootloader) {
                req.target_partition = selected_partition_path_;
            }
        }
        return req;
    }

    void refreshReview() {
        destructive_confirmed_ = false;
        review_confirm_host_->show();
        if (review_confirm_lay_) {
            while (QLayoutItem* it = review_confirm_lay_->takeAt(0)) {
                if (it->widget()) it->widget()->deleteLater();
                delete it;
            }
        }

        const InstallRequest req = buildCurrentRequest();
        current_plan_ = plan_install(req, disks_, host_env_, plan_text);

        std::string destructive_target = req.target_disk;
        if (req.mode == InstallMode::TargetPartition) destructive_target = req.target_partition;

        if (!current_plan_.valid) {
            showReviewText(QString::fromStdString(current_plan_.error));
        } else {
            QStringList lines;
            for (const auto& fix : current_plan_.auto_fixes) {
                lines << tr("✓ Auto-fix: ") + QString::fromStdString(fix);
            }
            for (const auto& step : current_plan_.steps) {
                lines << QStringLiteral("\u2022 ") + QString::fromStdString(step);
            }
            for (const auto& warn : current_plan_.warnings) {
                lines << QStringLiteral("\u26A0 ") + QString::fromStdString(warn);
            }
            showReviewText(lines.join(QLatin1Char('\n')));

            if (needsConfirmation() && review_confirm_lay_) {
                auto* toggle = new OobeToggleRow(
                    selected_mode_ == InstallMode::RepairBootloader
                        ? tr("Repair startup for %1").arg(QString::fromStdString(req.target_partition))
                        : tr("Erase %1").arg(QString::fromStdString(destructive_target)),
                    false, review_confirm_host_);
                connect(toggle, &OobeToggleRow::toggled, this, [this](bool checked) {
                    destructive_confirmed_ = checked;
                    updateChrome();
                });
                review_confirm_lay_->addWidget(toggle);
            }
        }
        updateChrome();
    }

    // ── Page 4: OOBE-Styled Install Progress ─────────────────────────────────
    QWidget* buildInstallProgressPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 6, 0);
        col->setSpacing(12);

        install_step_lbl_ = new QLabel(tr("Verifying offline OS image..."), host);
        install_step_lbl_->setTextFormat(Qt::PlainText);
        install_step_lbl_->setFont(oobe_font(17, QFont::DemiBold, -0.2));
        install_step_lbl_->setWordWrap(true);
        col->addWidget(install_step_lbl_);

        install_bar_ = new OobeProgressBar(host);
        col->addWidget(install_bar_);

        install_detail_lbl_ = new QLabel(tr("Installing directly from local media."), host);
        install_detail_lbl_->setTextFormat(Qt::PlainText);
        install_detail_lbl_->setFont(oobe_font(13, QFont::Normal));
        install_detail_lbl_->setWordWrap(true);
        col->addWidget(install_detail_lbl_);

        toggle_log_ = new QuietLink(tr("Show install log"), false, host);
        connect(toggle_log_, &QAbstractButton::clicked, this, [this]() {
            setInstallLogVisible(!install_log_->isVisible());
        });
        col->addWidget(toggle_log_, 0, Qt::AlignLeft);

        install_log_ = new QPlainTextEdit(host);
        install_log_->setMaximumBlockCount(4000);
        install_log_->setReadOnly(true);
        install_log_->setFrameShape(QFrame::NoFrame);
        install_log_->setFixedHeight(220);
        install_log_->setFont(finn_mono_font(11.0, QFont::Normal));
        install_log_->setVisible(false);
        col->addWidget(install_log_);
        col->addStretch(1);

        return create_oobe_split_page(QStringLiteral("download"),
                                      tr("Applying changes"),
                                      tr("This takes a few minutes."),
                                      host, &install_sub_lbl_);
    }

    void parseInstallStepLine(const QString& line) {
        if (line == QLatin1String("===== MANAGED SETUP =====")) {
            install_step_lbl_->setText(install_step_text(QStringLiteral("MANAGED SETUP")));
            return;
        }
        static const QRegularExpression step_re(QStringLiteral(R"(^=====\s*\[(\d+)/(\d+)\]\s*(.+?)\s*=====$)"));
        const auto m = step_re.match(line);
        if (m.hasMatch()) {
            bool valid = false;
            const int cur = m.captured(1).toInt(&valid);
            const int tot = m.captured(2).toInt();
            if (!valid || tot <= 0 || cur > tot) return;
            const QString label = m.captured(3).trimmed();
            if (install_step_lbl_) {
                install_step_lbl_->setText(selected_mode_ == InstallMode::RepairBootloader && cur == 0
                    ? tr("Checking the selected system.") : install_step_text(label));
            }
            if (install_detail_lbl_) {
                install_detail_lbl_->setText(tr("Step %1 of %2").arg(cur).arg(tot));
            }
            if (install_bar_) install_bar_->setProgress(static_cast<double>(cur) / static_cast<double>(tot));
        }
    }

    void setInstallLogVisible(bool visible) {
        install_log_->setVisible(visible);
        toggle_log_->setLabelText(visible ? tr("Hide install log") : tr("Show install log"));
    }

    void readInstallerOutput(QProcess* proc, bool finished) {
        // A pipe read can split a progress marker or a UTF-8 character.
        while (proc->canReadLine() || (finished && proc->bytesAvailable() > 0)) {
            const auto line = QString::fromUtf8(proc->readLine()).trimmed();
            if (line.isEmpty()) continue;
            install_log_->appendPlainText(line);
            if (line == (selected_mode_ == InstallMode::RepairBootloader
                         ? QStringLiteral("FINN_BOOT_REPAIR_COMPLETE") : QStringLiteral("FINN_INSTALL_COMPLETE"))) {
                install_completed_ = true;
            }
            if (install_error_.isEmpty() && line.startsWith(QStringLiteral("error: "))) {
                install_error_ = line.mid(7);
            }
            parseInstallStepLine(line);
        }
    }

    void showInstallFailure(const QString& detail) {
        install_failed_ = true;
        install_bar_->stop();
        install_step_lbl_->setText(selected_mode_ == InstallMode::RepairBootloader
            ? tr("Startup repair did not complete") : tr("Installation did not complete"));
        install_detail_lbl_->setText(install_error_.isEmpty() ? detail : install_error_);
        install_log_->appendPlainText(detail);
        setInstallLogVisible(true);
        // A failed attempt may have changed the table before it stopped.
        disks_.clear();
        detected_oses_.clear();
        updateChrome();
    }

    void startInstall() {
        if (!current_plan_.valid || current_plan_.finn_install_args.empty()) return;
        if (needsConfirmation() && !destructive_confirmed_) return;
        if (!writableDiskAt(selected_disk_idx_)) return;
        const auto fresh = probe_system_disks();
        if (plan_install(buildCurrentRequest(), fresh, host_env_, plan_text) != current_plan_) {
            disks_ = fresh;
            detected_oses_ = detect_oses(disks_);
            current_plan_ = {};
            destructive_confirmed_ = false;
            showReviewText(tr("The drive or partition layout changed. Go back and review the target again."));
            review_confirm_host_->hide();
            updateChrome();
            return;
        }
        install_failed_ = false;
        install_completed_ = false;
        install_error_.clear();
        goTo(PageInstallProgress);
        install_log_->clear();
        setInstallLogVisible(false);
        install_step_lbl_->setText(tr("Starting offline installer..."));
        install_detail_lbl_->setText(selected_mode_ == InstallMode::RepairBootloader
            ? tr("Checking the selected system.") : tr("Verifying local image integrity."));
        install_bar_->setIndeterminate();

        auto* proc = new QProcess(this);
        proc->setProcessChannelMode(QProcess::MergedChannels);
        QStringList args;
        for (const auto& a : current_plan_.finn_install_args) {
            args << QString::fromStdString(a);
        }
        // Keep the live choice local to Recovery unless provisioning a new system.
        if (keyboard_selected_ && selected_mode_ != InstallMode::ReinstallPreserveData &&
            selected_mode_ != InstallMode::RepairBootloader) {
            const auto& kb = world_kb_layouts_[static_cast<std::size_t>(kb_idx_)];
            QString name = kb.xkb_layout;
            if (!kb.xkb_variant.isEmpty()) name += QLatin1Char(':') + kb.xkb_variant;
            args << QStringLiteral("--keyboard") << name;
        }
        connect(proc, &QProcess::readyReadStandardOutput, this, [this, proc]() {
            readInstallerOutput(proc, false);
        });
        connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
            if (error != QProcess::FailedToStart) return;
            showInstallFailure(tr("Could not start the installer. %1").arg(proc->errorString()));
            proc->deleteLater();
        });
        connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished),
                this, [this, proc](int code, QProcess::ExitStatus st) {
                    readInstallerOutput(proc, true);
                    proc->deleteLater();
                    if (st == QProcess::NormalExit && code == 0 && install_completed_) {
                        disks_.clear();
                        detected_oses_.clear();
                        install_bar_->setProgress(1.0);
                        showInstallResult();
                        goTo(PageComplete);
                    } else if (st == QProcess::NormalExit && code == 0) {
                        showInstallFailure(tr("The installer exited without confirming completion. Check the log before retrying."));
                    } else {
                        showInstallFailure(st == QProcess::CrashExit
                            ? tr("The installer stopped unexpectedly.")
                            : tr("Installer exited with code %1.").arg(code));
                    }
                });
        proc->start(installer_, args);
    }

    // ── Page 5: Plain, calm OOBE-matched Completion Screen ───────────────────
    QWidget* buildCompletePage() {
        auto* page = new QWidget();
        page->setAutoFillBackground(false);

        auto* col = new QVBoxLayout(page);
        col->setContentsMargins(oobe_gutter(), 0, oobe_gutter(), 0);
        col->setSpacing(0);

        col->addStretch(45);
        complete_icon_lbl_ = new QLabel(page);
        complete_icon_lbl_->setFixedSize(64, 64);
        complete_icon_lbl_->setAlignment(Qt::AlignCenter);
        col->addWidget(complete_icon_lbl_, 0, Qt::AlignHCenter);
        col->addSpacing(24);

        complete_title_ = new QLabel(tr("You’re all set"), page);
        complete_title_->setFont(oobe_font(32, QFont::DemiBold, -0.7));
        complete_title_->setAlignment(Qt::AlignCenter);
        col->addWidget(complete_title_, 0, Qt::AlignHCenter);
        col->addSpacing(10);

        complete_sub_ = new QLabel(
            tr("Remove installation media and restart."), page);
        complete_sub_->setFont(oobe_font(15, QFont::Normal));
        complete_sub_->setAlignment(Qt::AlignCenter);
        complete_sub_->setWordWrap(true);
        complete_sub_->setFixedWidth(440);
        col->addWidget(complete_sub_, 0, Qt::AlignHCenter);
        col->addSpacing(36);

        auto* restart_pill = new OobeGetStartedPill(tr("Restart now"), page);
        connect(restart_pill, &QAbstractButton::clicked, this, []() {
            QProcess::startDetached(QStringLiteral("systemctl"), {QStringLiteral("reboot")});
        });
        col->addWidget(restart_pill, 0, Qt::AlignHCenter);
        col->addSpacing(14);

        auto* back_hub = new QuietLink(tr("Back to Recovery"), false, page);
        connect(back_hub, &QAbstractButton::clicked, this, [this]() { goTo(PageHub); });
        col->addWidget(back_hub, 0, Qt::AlignHCenter);
        col->addStretch(55);

        auto sync_colors = [this]() {
            const auto& t = FinnThemeManager::instance().tokens();
            if (complete_icon_lbl_) {
                complete_icon_lbl_->setPixmap(FinnThemeManager::instance().iconPixmap(
                    QStringLiteral("boot-mark"), QSize(64, 64), t.ink,
                    complete_icon_lbl_->devicePixelRatioF()));
            }
            QPalette p1 = complete_title_->palette();
            p1.setColor(QPalette::WindowText, t.ink);
            complete_title_->setPalette(p1);
            QPalette p2 = complete_sub_->palette();
            p2.setColor(QPalette::WindowText, t.ink);
            complete_sub_->setPalette(p2);
        };
        connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged, page, sync_colors);
        sync_colors();
        return page;
    }

    // ── Page 6: Partition & Disk Utility (GPT & MBR Safe) ────────────────────
    QWidget* buildDiskUtilityPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 6, 0);
        col->setSpacing(10);

        du_disk_host_ = new QWidget(host);
        du_disk_lay_ = new QVBoxLayout(du_disk_host_);
        du_disk_lay_->setContentsMargins(0, 0, 0, 0);
        du_disk_lay_->setSpacing(4);
        col->addWidget(du_disk_host_);

        du_bar_ = new SlimPartitionBar(host);
        col->addWidget(du_bar_);

        du_list_host_ = new QWidget(host);
        du_list_lay_ = new QVBoxLayout(du_list_host_);
        du_list_lay_->setContentsMargins(0, 0, 0, 0);
        du_list_lay_->setSpacing(6);
        col->addWidget(du_list_host_);

        auto* act_row1 = new QHBoxLayout();
        act_row1->setSpacing(6);
        auto* b_new = new QuietLink(tr("New"), false, host);
        auto* b_del = new QuietLink(tr("Delete"), true, host);
        auto* b_fmt = new QuietLink(tr("Format"), true, host);
        auto* b_chk = new QuietLink(tr("First Aid"), false, host);
        auto* b_ref = new QuietLink(tr("Refresh"), false, host);
        connect(b_new, &QAbstractButton::clicked, this, [this]() {
            du_create_panel_->setVisible(!du_create_panel_->isVisible());
            updateNewPartitionSliderBounds();
        });
        connect(b_del, &QAbstractButton::clicked, this, &RecoveryWindow::deleteSelectedPartition);
        connect(b_fmt, &QAbstractButton::clicked, this, [this]() { runDiskAction(DiskOpKind::FormatExt4); });
        connect(b_chk, &QAbstractButton::clicked, this, [this]() { runDiskAction(DiskOpKind::FirstAidCheck); });
        connect(b_ref, &QAbstractButton::clicked, this, [this]() {
            disks_ = probe_system_disks();
            detected_oses_ = detect_oses(disks_);
            refreshDiskUtility();
            du_status_->setText(tr("Refreshed disk table."));
        });
        act_row1->addWidget(b_new);
        act_row1->addWidget(b_del);
        act_row1->addWidget(b_fmt);
        act_row1->addWidget(b_chk);
        act_row1->addWidget(b_ref);
        act_row1->addStretch(1);
        col->addLayout(act_row1);

        auto* act_row2 = new QHBoxLayout();
        act_row2->setSpacing(6);
        auto* b_gpt = new QuietLink(tr("New GPT"), true, host);
        auto* b_mbr = new QuietLink(tr("New MBR"), true, host);
        du_drive_actions_ = {b_new, b_gpt, b_mbr};
        du_partition_actions_ = {b_del, b_fmt, b_chk};
        connect(b_gpt, &QAbstractButton::clicked, this, [this]() { wipeDiskTable(PartitionTableKind::GPT); });
        connect(b_mbr, &QAbstractButton::clicked, this, [this]() { wipeDiskTable(PartitionTableKind::MBR); });
        act_row2->addWidget(b_gpt);
        act_row2->addWidget(b_mbr);
        act_row2->addStretch(1);
        col->addLayout(act_row2);

        du_create_panel_ = new QWidget(host);
        auto* cp = new QVBoxLayout(du_create_panel_);
        cp->setContentsMargins(0, 4, 0, 4);
        cp->setSpacing(6);

        du_new_size_lbl_ = new QLabel(du_create_panel_);
        du_new_size_lbl_->setTextFormat(Qt::PlainText);
        du_new_size_lbl_->setWordWrap(true);
        du_new_size_lbl_->setFont(oobe_font(13, QFont::Normal));
        du_new_size_slider_ = new QSlider(Qt::Horizontal, du_create_panel_);
        connect(du_new_size_slider_, &QSlider::valueChanged, this, &RecoveryWindow::updatePartitionSizeLabel);

        auto* cp_row = new QHBoxLayout();
        cp_row->setSpacing(8);
        auto* b_fs = new QuietLink(tr("FS: ext4"), false, du_create_panel_);
        connect(b_fs, &QAbstractButton::clicked, this, [this, b_fs]() {
            du_new_fs_ = (du_new_fs_ == QLatin1String("ext4")) ? QStringLiteral("btrfs")
                       : (du_new_fs_ == QLatin1String("btrfs")) ? QStringLiteral("fat32")
                       : QStringLiteral("ext4");
            b_fs->setLabelText(tr("FS: %1").arg(du_new_fs_));
            updateNewPartitionSliderBounds(false);
        });
        auto* b_efi = new QuietLink(tr("+512M EFI"), false, du_create_panel_);
        du_create_efi_ = b_efi;
        connect(b_efi, &QAbstractButton::clicked, this, [this]() {
            if (!writableDiskAt(du_selected_disk_)) return;
            const auto& d = disks_[static_cast<std::size_t>(du_selected_disk_)];
            const auto plan = plan_disk_create_partition(d, 0, false, "efi", plan_text);
            if (!plan.valid) { du_status_->setText(QString::fromStdString(plan.error)); return; }
            if (!confirmDiskChange(tr("Create and format a 512 MiB EFI partition on %1?")
                                       .arg(drive_label(d)), tr("Create partition"))) return;
            du_create_panel_->setVisible(false);
            QStringList args;
            for (const auto& a : plan.args) args << QString::fromStdString(a);
            runDiskCommand(QString::fromStdString(plan.program), args, QString::fromStdString(plan.summary));
        });
        auto* b_apply = new QuietLink(tr("Create & Format"), false, du_create_panel_);
        du_create_apply_ = b_apply;
        connect(b_apply, &QAbstractButton::clicked, this, &RecoveryWindow::createNewPartition);
        cp_row->addWidget(b_fs);
        cp_row->addWidget(b_efi);
        cp_row->addWidget(b_apply);
        cp_row->addStretch(1);

        cp->addWidget(du_new_size_lbl_);
        cp->addWidget(du_new_size_slider_);
        cp->addLayout(cp_row);
        du_create_panel_->setVisible(false);
        col->addWidget(du_create_panel_);

        du_status_ = new QLabel(host);
        du_status_->setTextFormat(Qt::PlainText);
        du_status_->setFont(oobe_font(12, QFont::Normal));
        du_status_->setWordWrap(true);
        col->addWidget(du_status_);
        col->addStretch(1);

        refreshDiskUtility();
        return create_oobe_split_page(QStringLiteral("hard-drive"),
                                      tr("Disks"),
                                      tr("Manage GPT or MBR partitions safely."),
                                      host);
    }

    void updatePartitionSizeLabel() {
        const int gib = du_new_size_slider_->value();
        du_new_size_lbl_->setText(gib == du_new_size_slider_->maximum()
            ? tr("Largest free region · %1 MiB (%2)").arg(du_max_mib_).arg(du_new_fs_)
            : tr("New partition · %1 GiB (%2)").arg(gib).arg(du_new_fs_));
    }

    void updateNewPartitionSliderBounds(bool reset = true) {
        if (!writableDiskAt(du_selected_disk_) || !du_new_size_slider_) return;
        const auto& d = disks_[static_cast<std::size_t>(du_selected_disk_)];
        const auto plan = plan_disk_create_partition(d, 0, true, du_new_fs_.toStdString(), plan_text);
        du_create_efi_->setEnabled(plan_disk_create_partition(d, 0, false, "efi", plan_text).valid);
        du_create_apply_->setEnabled(plan.valid);
        du_new_size_slider_->setVisible(plan.valid);
        if (!plan.valid) {
            du_new_size_lbl_->setText(QString::fromStdString(plan.error));
            return;
        }
        // The last stop fills the largest aligned gap, including a fractional GiB.
        du_max_mib_ = plan.new_partition_bytes / (1024 * 1024);
        const auto max = static_cast<int>(std::min<std::uint64_t>((du_max_mib_ + 1023) / 1024,
                                                                  std::numeric_limits<int>::max()));
        du_new_size_slider_->setRange(1, max);
        du_new_size_slider_->setEnabled(max > 1);
        if (reset) du_new_size_slider_->setValue(max);
        updatePartitionSizeLabel();
    }

    void refreshDiskUtility() {
        if (!du_list_lay_ || !du_disk_lay_) return;
        while (QLayoutItem* it = du_disk_lay_->takeAt(0)) { if (it->widget()) it->widget()->deleteLater(); delete it; }
        while (QLayoutItem* it = du_list_lay_->takeAt(0)) { if (it->widget()) it->widget()->deleteLater(); delete it; }
        du_disk_rows_.clear();
        du_part_rows_.clear();
        du_parts_.clear();
        du_create_panel_->hide();
        if (!writableDiskAt(du_selected_disk_)) {
            du_selected_disk_ = first_installable_disk_index(disks_);
        }
        const bool editable = writableDiskAt(du_selected_disk_);
        du_bar_->setVisible(editable);
        for (auto* action : du_drive_actions_) action->setEnabled(editable);
        for (auto* action : du_partition_actions_) action->setEnabled(false);

        for (int di = 0; di < static_cast<int>(disks_.size()); ++di) {
            const auto& d = disks_[static_cast<std::size_t>(di)];
            auto* row = new OobeOptionRow(drive_label(d), di == du_selected_disk_, du_disk_host_);
            row->setEnabled(writable_disk(d));
            connect(row, &OobeOptionRow::clicked, this, [this, di]() {
                du_selected_disk_ = di;
                du_selected_part_ = 0;
                refreshDiskUtility();
            });
            du_disk_rows_.push_back(row);
            du_disk_lay_->addWidget(row);
        }

        if (!editable) {
            auto* l = new QLabel(tr("No writable drives detected."), du_list_host_);
            l->setFont(oobe_font(15, QFont::Normal));
            du_list_lay_->addWidget(l);
            return;
        }
        const auto& sel_disk = disks_[static_cast<std::size_t>(du_selected_disk_)];
        for (auto* action : du_partition_actions_) action->setEnabled(!sel_disk.partitions.empty());
        du_bar_->setDisk(sel_disk);
        if (du_selected_part_ >= static_cast<int>(sel_disk.partitions.size())) du_selected_part_ = 0;

        for (int pi = 0; pi < static_cast<int>(sel_disk.partitions.size()); ++pi) {
            const auto& part = sel_disk.partitions[static_cast<std::size_t>(pi)];
            du_parts_.push_back(part);
            QString tag = part.is_esp ? QStringLiteral("EFI")
                        : part.is_bios_boot ? QStringLiteral("BIOS")
                        : part.is_recovery_part ? tr("Recovery")
                        : QString::fromStdString(part.fstype.empty() ? "raw" : part.fstype);
            const QString lbl = QStringLiteral("%1  %2").arg(QString::fromStdString(part.path), tag);
            auto* row = new OobeOptionRow(lbl, pi == du_selected_part_, du_list_host_);
            connect(row, &OobeOptionRow::clicked, this, [this, pi]() {
                du_selected_part_ = pi;
                for (int j = 0; j < static_cast<int>(du_part_rows_.size()); ++j) {
                    du_part_rows_[static_cast<std::size_t>(j)]->setSelected(j == pi);
                }
            });
            du_part_rows_.push_back(row);
            du_list_lay_->addWidget(row);
        }

        if (du_parts_.empty()) {
            auto* row = new OobeOptionRow(
                tr("%1  (unpartitioned)").arg(QString::fromStdString(sel_disk.path)),
                true, du_list_host_);
            du_part_rows_.push_back(row);
            du_list_lay_->addWidget(row);
        }
        updateNewPartitionSliderBounds();
    }

    bool confirmDiskChange(const QString& message, const QString& action) {
        QMessageBox dialog(QMessageBox::Warning, tr("Disk Utility"), {},
                           QMessageBox::Cancel, this);
        dialog.setTextFormat(Qt::PlainText);
        dialog.setText(message);
        dialog.button(QMessageBox::Cancel)->setText(tr("Cancel"));
        auto* confirm = dialog.addButton(action, QMessageBox::DestructiveRole);
        dialog.setDefaultButton(QMessageBox::Cancel);
        dialog.setEscapeButton(QMessageBox::Cancel);
        if (pointer_overlay_) {
            pointer_overlay_->hide();
            new FinnPointerOverlay(&dialog);
        }
        dialog.exec();
        if (pointer_overlay_) pointer_overlay_->show();
        return dialog.clickedButton() == confirm;
    }

    void setDiskBusy(bool busy) {
        // Refreshing or leaving during a write would allow another action on stale partitions.
        du_busy_ = busy;
        du_disk_host_->parentWidget()->setEnabled(!busy);
        nav_back_->setEnabled(!busy);
    }

    void runDiskCommand(const QString& program, const QStringList& args, const QString& ok_msg) {
        if (QStandardPaths::findExecutable(program).isEmpty()) {
            du_status_->setText(tr("%1 is not available on this host.").arg(program));
            return;
        }
        du_status_->setText(tr("Running %1...").arg(program));
        setDiskBusy(true);
        auto* proc = new QProcess(this);
        proc->setProcessChannelMode(QProcess::MergedChannels);
        connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
            if (error != QProcess::FailedToStart) return;
            setDiskBusy(false);
            du_status_->setText(proc->errorString());
            proc->deleteLater();
        });
        connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished),
                this, [this, proc, ok_msg](int code, QProcess::ExitStatus st) {
                    const QString out = QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
                    proc->deleteLater();
                    if (st == QProcess::NormalExit && code == 0) {
                        du_status_->setText(ok_msg);
                    } else {
                        const QString last_line = out.section(QLatin1Char('\n'), -1).trimmed();
                        du_status_->setText(last_line.isEmpty()
                            ? tr("Operation failed (exit %1).").arg(code)
                            : last_line);
                    }
                    ensureDisksFresh(true);
                    refreshDiskUtility();
                    setDiskBusy(false);
                });
        proc->start(program, args);
    }

    void createNewPartition() {
        if (!writableDiskAt(du_selected_disk_)) return;
        const auto& d = disks_[static_cast<std::size_t>(du_selected_disk_)];
        const int size_gib = du_new_size_slider_->value();
        const bool use_all = size_gib == du_new_size_slider_->maximum();
        const auto plan = plan_disk_create_partition(
            d, static_cast<std::uint64_t>(size_gib),
            use_all, du_new_fs_.toStdString(), plan_text);
        if (!plan.valid) { du_status_->setText(QString::fromStdString(plan.error)); return; }
        if (!confirmDiskChange(tr("Create and format a %1 MiB %2 partition on %3?")
                                   .arg(plan.new_partition_bytes / (1024 * 1024)).arg(du_new_fs_, drive_label(d)),
                               tr("Create partition"))) return;
        du_create_panel_->setVisible(false);
        QStringList args;
        for (const auto& a : plan.args) args << QString::fromStdString(a);
        runDiskCommand(QString::fromStdString(plan.program), args, QString::fromStdString(plan.summary));
    }

    void deleteSelectedPartition() {
        if (!writableDiskAt(du_selected_disk_)) return;
        if (du_selected_part_ < 0 || du_selected_part_ >= static_cast<int>(du_parts_.size())) {
            du_status_->setText(tr("Select a partition to delete."));
            return;
        }
        const auto& d = disks_[static_cast<std::size_t>(du_selected_disk_)];
        const auto& part = du_parts_[static_cast<std::size_t>(du_selected_part_)];
        const auto plan = plan_disk_delete_partition(d, part, plan_text);
        if (!plan.valid) { du_status_->setText(QString::fromStdString(plan.error)); return; }
        if (!confirmDiskChange(tr("Delete %1? The data on this partition will be lost.")
                                   .arg(QString::fromStdString(part.path)), tr("Delete partition"))) return;
        QStringList args;
        for (const auto& a : plan.args) args << QString::fromStdString(a);
        runDiskCommand(QString::fromStdString(plan.program), args, QString::fromStdString(plan.summary));
    }

    void wipeDiskTable(PartitionTableKind kind) {
        if (!writableDiskAt(du_selected_disk_)) return;
        const auto& d = disks_[static_cast<std::size_t>(du_selected_disk_)];
        const auto plan = (kind == PartitionTableKind::MBR)
            ? plan_disk_wipe_mbr(d, plan_text) : plan_disk_wipe_gpt(d, plan_text);
        if (!plan.valid) { du_status_->setText(QString::fromStdString(plan.error)); return; }
        const auto table = kind == PartitionTableKind::MBR ? QStringLiteral("MBR") : QStringLiteral("GPT");
        if (!confirmDiskChange(tr("Create a new %1 table on %2? This erases all partitions on the drive.")
                                   .arg(table, drive_label(d)), tr("Erase drive"))) return;
        QStringList args;
        for (const auto& a : plan.args) args << QString::fromStdString(a);
        runDiskCommand(QString::fromStdString(plan.program), args, QString::fromStdString(plan.summary));
    }

    void runDiskAction(DiskOpKind kind) {
        if (!writableDiskAt(du_selected_disk_)) return;
        if (du_selected_part_ < 0 || du_selected_part_ >= static_cast<int>(du_parts_.size())) {
            du_status_->setText(tr("Select a partition first."));
            return;
        }
        const auto& part = du_parts_[static_cast<std::size_t>(du_selected_part_)];
        const auto& disk = disks_[static_cast<std::size_t>(du_selected_disk_)];
        const auto plan = plan_offline_disk_op(kind, disk, part, plan_text);
        if (!plan.valid) { du_status_->setText(QString::fromStdString(plan.error)); return; }
        if (kind == DiskOpKind::FormatExt4 &&
            !confirmDiskChange(tr("Format %1 as ext4? This erases all data on the partition.")
                                   .arg(QString::fromStdString(part.path)), tr("Format"))) return;
        QStringList args;
        for (const auto& a : plan.args) args << QString::fromStdString(a);
        runDiskCommand(QString::fromStdString(plan.program), args, QString::fromStdString(plan.summary));
    }

    // ── Page 7: Bootloader Repair ────────────────────────────────────────────
    QWidget* buildBootRepairPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 6, 0);
        col->setSpacing(8);

        const QStringList opts = {
            tr("Reinstall FinnOS bootloader"),
            tr("Scan for installed systems"),
            tr("Show firmware boot status"),
        };
        for (int i = 0; i < opts.size(); ++i) {
            auto* row = new OobeOptionRow(opts[i], i == 0, host);
            connect(row, &OobeOptionRow::clicked, this, [this, i]() {
                boot_choice_ = i;
                for (int j = 0; j < static_cast<int>(boot_rows_.size()); ++j) {
                    boot_rows_[static_cast<std::size_t>(j)]->setSelected(j == i);
                }
            });
            boot_rows_.push_back(row);
            col->addWidget(row);
        }

        boot_status_ = new QLabel(host);
        boot_status_->setTextFormat(Qt::PlainText);
        boot_status_->setFont(oobe_font(12, QFont::Normal));
        boot_status_->setWordWrap(true);
        col->addSpacing(8);
        col->addWidget(boot_status_);
        col->addStretch(1);

        return create_oobe_split_page(QStringLiteral("shield"),
                                      tr("Repair startup"),
                                      tr("Fixes UEFI, GRUB, missing ESP, and dual-boot entries."),
                                      host);
    }

    void runBootRepair() {
        if (host_env_.owner_signed_live) return;
        if (boot_choice_ == 0) {
            selected_mode_ = InstallMode::RepairBootloader;
            ensureDisksFresh(true);
            refreshTargets();
            goTo(PageInstallTarget);
            return;
        }
        if (boot_choice_ == 1) {
            ensureDisksFresh(true);
            QStringList found;
            for (const auto& os : detected_oses_) {
                if (!os.partition_path.empty()) {
                    found << QString::fromStdString(os.partition_path + "  " + os.name);
                }
            }
            boot_status_->setText(found.isEmpty() ? tr("No recognized system volumes found.")
                                                  : found.join(QLatin1Char('\n')));
            return;
        }

        // The status command describes the running firmware. A failed plan
        // must never fall through to a write against the live system's ESP.
        const QString bootctl = QStandardPaths::findExecutable(QStringLiteral("bootctl"));
        if (bootctl.isEmpty()) {
            boot_status_->setText(tr("bootctl is unavailable on this system."));
            return;
        }
        boot_status_->setText(tr("Reading firmware boot status…"));
        nav_next_->setEnabled(false);
        auto* proc = new QProcess(this);
        proc->setProcessChannelMode(QProcess::MergedChannels);
        connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
            if (error != QProcess::FailedToStart) return;
            boot_status_->setText(proc->errorString());
            proc->deleteLater();
            updateChrome();
        });
        connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished),
                this, [this, proc](int code, QProcess::ExitStatus status) {
                    const auto output = QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
                    proc->deleteLater();
                    updateChrome();
                    if (stack_->currentIndex() != PageBootRepair) return;
                    if (status != QProcess::NormalExit || code || output.isEmpty()) {
                        boot_status_->setText(output.isEmpty() ? tr("Firmware status unavailable.")
                                                               : output.section(QLatin1Char('\n'), -1));
                        return;
                    }
                    boot_status_->clear();
                    QMessageBox report(QMessageBox::Information, tr("Firmware boot status"),
                                       tr("Boot information for the current session."), QMessageBox::Ok, this);
                    report.setDetailedText(output);
                    report.exec();
                });
        proc->start(bootctl, {QStringLiteral("--no-pager"), QStringLiteral("status")});
    }

    // ── Page 8: System Logs & Offline Image Integrity Verification ───────────
    QWidget* buildLogsPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 6, 0);
        col->setSpacing(8);

        auto* tabs = new QHBoxLayout();
        tabs->setSpacing(4);
        const QStringList sources = {
            tr("Summary"),
            tr("Integrity"),
            QStringLiteral("dmesg"),
            QStringLiteral("lsblk"),
            tr("Install"),
        };
        for (int i = 0; i < sources.size(); ++i) {
            auto* b = new QuietLink(sources[i], false, host);
            connect(b, &QAbstractButton::clicked, this, [this, i]() {
                log_source_idx_ = i;
                refreshLogs();
            });
            tabs->addWidget(b);
        }
        tabs->addStretch(1);
        col->addLayout(tabs);

        logs_edit_ = new QPlainTextEdit(host);
        logs_edit_->setReadOnly(true);
        logs_edit_->setFrameShape(QFrame::NoFrame);
        logs_edit_->setFixedHeight(310);
        logs_edit_->setFont(finn_mono_font(11.0, QFont::Normal));
        col->addWidget(logs_edit_);
        col->addStretch(1);

        return create_oobe_split_page(QStringLiteral("terminal-square"),
                                      tr("System logs"),
                                      tr("Image integrity, storage, kernel & install logs."),
                                      host);
    }

    void refreshLogs() {
        const int source = log_source_idx_;
        logs_edit_->setPlainText(source == 1 ? tr("Verifying installation image…") : tr("Reading logs…"));
        if (log_jobs_[source]) return;
        auto* job = new QFutureWatcher<QString>(this);
        log_jobs_[source] = job;
        connect(job, &QFutureWatcher<QString>::finished, this, [this, source, job] {
            log_jobs_[source] = nullptr;
            job->deleteLater();
            if (source != log_source_idx_) return;
            logs_edit_->setPlainText(job->result());
            if (source == 2 || source == 4) {
                auto* bar = logs_edit_->verticalScrollBar();
                bar->setValue(bar->maximum());
            }
        });
        job->setFuture(QtConcurrent::run(readLogs, source, host_env_, disks_, detected_oses_));
    }

    static QString readLogs(int source, HostEnvironment env, const std::vector<DiskInfo>& disks,
                            const std::vector<DetectedOs>& systems) {
        auto run_cap = [](const QString& prog, const QStringList& args) -> QString {
            if (QStandardPaths::findExecutable(prog).isEmpty()) {
                return tr("%1 is not available on this host.").arg(prog);
            }
            QProcess p;
            p.setProcessChannelMode(QProcess::MergedChannels);
            p.start(prog, args);
            if (!p.waitForFinished(2500)) { p.kill(); return tr("%1 timed out.").arg(prog); }
            const QString out = QString::fromUtf8(p.readAllStandardOutput()).trimmed();
            return out.isEmpty() ? tr("(no output)") : out;
        };

        if (source == 1) {
            env.image = discover_offline_image();
            const bool ok = verify_offline_image(env.image);
            QString txt;
            txt += tr("Offline OS Image Integrity Check\n");
            txt += QStringLiteral("────────────────────────────────\n");
            txt += tr("Firmware: %1\n").arg(
                QString::fromUtf8(firmware_mode_label(env.firmware).data(),
                                  static_cast<int>(firmware_mode_label(env.firmware).size())));
            txt += tr("Source:   %1\n").arg(
                env.image.found ? QString::fromStdString(env.image.source_path)
                                      : tr("(none found)"));
            txt += tr("Checksum: %1\n").arg(
                env.image.checksum_path.empty() ? tr("(no .sha512 sidecar)")
                                                      : QString::fromStdString(env.image.checksum_path));
            txt += tr("Status:   %1\n").arg(ok ? tr("PASS") : tr("FAIL"));
            txt += tr("Detail:   %1\n").arg(QString::fromStdString(env.image.integrity_detail));
            return txt;
        }
        if (source == 2) {
            return run_cap(QStringLiteral("dmesg"), {QStringLiteral("--color=never")});
        }
        if (source == 3) {
            return run_cap(QStringLiteral("lsblk"),
                                             {QStringLiteral("-o"),
                                              QStringLiteral("NAME,SIZE,TYPE,PTTYPE,FSTYPE,LABEL,MOUNTPOINT")});
        }
        if (source == 4) {
            QFile f(QStringLiteral("/tmp/finn-install.log"));
            if (!f.exists()) {
                return tr("No /tmp/finn-install.log found yet.");
            } else if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
                const QString body = QString::fromUtf8(f.readAll());
                return body.isEmpty() ? tr("Install log is empty.") : body;
            } else {
                return tr("Could not open /tmp/finn-install.log.");
            }
        }

        QString txt = run_cap(QStringLiteral("uname"), {QStringLiteral("-a")});
        txt += tr("\nFirmware: %1\nOffline image: %2\nDetected disks: %3\nDetected OSes: %4\n")
                   .arg(QString::fromUtf8(firmware_mode_label(env.firmware).data(),
                                          static_cast<int>(firmware_mode_label(env.firmware).size())),
                        env.image.found ? QString::fromStdString(env.image.source_path)
                                              : tr("not found"))
                   .arg(disks.size()).arg(systems.size());
        for (const auto& d : disks) {
            txt += QStringLiteral("  %1 (%2, %3)%4\n")
                       .arg(QString::fromStdString(d.path),
                            QString::fromStdString(format_bytes(d.size_bytes)),
                            d.table_kind == PartitionTableKind::None
                                ? tr("Unpartitioned")
                                : QString::fromUtf8(partition_table_label(d.table_kind)),
                            d.is_live_medium ? tr(" [LIVE MEDIA]") : QString());
        }
        for (const auto& os : systems) {
            txt += tr("  OS: %1 — %2\n")
                       .arg(QString::fromStdString(os.name),
                            QString::fromStdString(os.detail));
        }
        return txt;
    }

    // ── Page 9: World Keyboard Layout Picker (OOBE Exact) ────────────────────
    QWidget* buildKeyboardPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        host->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Expanding);
        host->setAttribute(Qt::WA_TranslucentBackground, true);

        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 0, 0);
        col->setSpacing(10);

        auto* search = new OobeInputField(tr("Search keyboard layouts (it, de, jp...)"), false, host);
        kb_search_ = search->lineEdit();
        connect(kb_search_, &QLineEdit::textChanged, this, &RecoveryWindow::rebuildKeyboardList);
        connect(kb_search_, &QLineEdit::returnPressed, this, [this] {
            const auto query = kb_search_->text().trimmed();
            for (const auto& entry : kb_rows_) {
                const auto index = entry.first;
                const auto& kb = world_kb_layouts_[static_cast<std::size_t>(index)];
                if (kb_rows_.size() == 1 || !kb.code_badge.compare(query, Qt::CaseInsensitive) ||
                    !keyboard_name(kb).compare(query, Qt::CaseInsensitive) ||
                    !kb.display_name.compare(query, Qt::CaseInsensitive)) {
                    applyKeyboardLayout(index);
                    return;
                }
            }
        });
        col->addWidget(search);
        kb_status_ = new QLabel(host);
        kb_status_->setFont(oobe_font(12, QFont::Normal));
        kb_status_->setText(tr("Enter a layout code and press Return. Esc goes back."));
        kb_status_->setWordWrap(true);
        col->addWidget(kb_status_);

        kb_prog_list_ = new OobeProgressiveList(host);
        col->addWidget(kb_prog_list_, 1);

        rebuildKeyboardList({});
        return create_oobe_split_page(
            QStringLiteral("keyboard"),
            tr("How do you type?"),
            tr("%1 world layouts available. Applied live.").arg(world_kb_layouts_.size()),
            host);
    }

    void rebuildKeyboardList(const QString& filter) {
        if (!kb_prog_list_) return;
        kb_prog_list_->scrollToTop();
        auto* lay = kb_prog_list_->listLayout();
        while (QLayoutItem* it = lay->takeAt(0)) { if (QWidget* w = it->widget()) w->deleteLater(); delete it; }
        kb_rows_.clear();

        const QString q = filter.trimmed();
        for (int i = 0; i < static_cast<int>(world_kb_layouts_.size()); ++i) {
            const auto& kb = world_kb_layouts_[static_cast<std::size_t>(i)];
            const QString name = keyboard_name(kb);
            if (!q.isEmpty() &&
                !name.contains(q, Qt::CaseInsensitive) &&
                !kb.display_name.contains(q, Qt::CaseInsensitive) &&
                !kb.xkb_layout.contains(q, Qt::CaseInsensitive) &&
                !kb.code_badge.contains(q, Qt::CaseInsensitive)) {
                continue;
            }
            auto* row = new OobeOptionRow(name,
                                          i == kb_idx_, kb_prog_list_->hostWidget());
            connect(row, &OobeOptionRow::clicked, this, [this, i]() { applyKeyboardLayout(i); });
            kb_rows_.emplace_back(i, row);
            lay->addWidget(row);
        }
        lay->addStretch(1);
    }

    // ── Page 10: Network / Wi-Fi (Exact OOBE Split Layout) ───────────────────
    QWidget* buildNetworkPage() {
        auto* host = new QWidget();
        host->setFixedWidth(oobe_content_width() + 6);
        host->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Expanding);
        host->setAttribute(Qt::WA_TranslucentBackground, true);
        auto* col = new QVBoxLayout(host);
        col->setContentsMargins(0, 0, 0, 0);
        col->setSpacing(8);

        net_prog_list_ = new OobeProgressiveList(host);
        col->addWidget(net_prog_list_, 1);

        auto* bar = new QHBoxLayout();
        bar->setSpacing(10);
        auto* rescan = new QuietLink(tr("Rescan Wi-Fi"), false, host);
        connect(rescan, &QAbstractButton::clicked, this, &RecoveryWindow::refreshNetwork);
        net_status_lbl_ = new QLabel(host);
        net_status_lbl_->setFont(oobe_font(12, QFont::Normal));
        net_status_lbl_->setTextFormat(Qt::PlainText);
        net_status_lbl_->setWordWrap(true);
        bar->addWidget(rescan);
        bar->addWidget(net_status_lbl_, 1);
        col->addLayout(bar);

        return create_oobe_split_page(QStringLiteral("wifi-02"),
                                      tr("Where do we connect?"),
                                      tr("Optional — FinnOS installs completely offline."),
                                      host);
    }

    QString promptWifiPassphrase(const QString& ssid) {
        const auto& t = FinnThemeManager::instance().tokens();
        QDialog dlg(this);
        dlg.setWindowTitle(tr("Wi-Fi Password"));
        dlg.setWindowFlags(Qt::Dialog | Qt::FramelessWindowHint);
        dlg.setModal(true);

        auto* root = new QVBoxLayout(&dlg);
        root->setContentsMargins(24, 22, 24, 22);
        root->setSpacing(14);

        auto* title = new QLabel(tr("Connect to %1").arg(ssid), &dlg);
        title->setFont(oobe_font(17, QFont::DemiBold, -0.2));
        root->addWidget(title);

        auto* field = new OobeInputField(tr("Wi-Fi Password"), true, &dlg);
        root->addWidget(field);

        auto* btn_row = new QHBoxLayout();
        btn_row->setSpacing(10);
        btn_row->addStretch(1);
        auto* cancel_btn = new QuietLink(tr("Cancel"), false, &dlg);
        auto* join_btn = new QuietLink(tr("Connect"), false, &dlg);
        btn_row->addWidget(cancel_btn);
        btn_row->addWidget(join_btn);
        root->addLayout(btn_row);

        QPalette dpal = dlg.palette();
        dpal.setColor(QPalette::Window, t.tile);
        dpal.setColor(QPalette::WindowText, t.ink);
        dlg.setPalette(dpal);
        dlg.setAutoFillBackground(true);

        connect(cancel_btn, &QAbstractButton::clicked, &dlg, &QDialog::reject);
        connect(join_btn, &QAbstractButton::clicked, &dlg, &QDialog::accept);
        connect(field->lineEdit(), &QLineEdit::returnPressed, &dlg, &QDialog::accept);
        field->lineEdit()->setFocus();

        if (pointer_overlay_) {
            pointer_overlay_->hide();
            new FinnPointerOverlay(&dlg);
        }
        const int result = dlg.exec();
        if (pointer_overlay_) pointer_overlay_->show();
        return (result == QDialog::Accepted) ? field->text() : QString();
    }

    void connectWifiNetwork(QString ssid, bool secured) {
        const QString password = secured ? promptWifiPassphrase(ssid) : QString();
        if (secured && password.isEmpty()) return;
        net_message_ = tr("Connecting to %1…").arg(ssid);
        net_status_lbl_->setText(net_message_);
        finn::sys::FinnDesktopServices::instance().connectWifi(ssid, password);
    }

    void refreshNetwork() {
        net_message_.clear();
        net_status_lbl_->setText(tr("Scanning networks…"));
        finn::sys::FinnDesktopServices::instance().refreshNetwork();
    }

    void showNetwork() {
        if (!net_prog_list_) return;
        const auto& net = finn::sys::FinnDesktopServices::instance().network();
        auto* lay = net_prog_list_->listLayout();
        while (QLayoutItem* item = lay->takeAt(0)) {
            if (QWidget* widget = item->widget()) widget->deleteLater();
            delete item;
        }
        auto* host = net_prog_list_->hostWidget();
        if (net.wired_connected) lay->addWidget(new OobeOptionRow(tr("Ethernet"), true, host));
        QStringList seen;
        for (const auto& wifi : net.networks) {
            if (seen.contains(wifi.ssid)) continue;
            seen.append(wifi.ssid);
            auto* row = new OobeOptionRow(wifi.ssid, wifi.active, host);
            connect(row, &OobeOptionRow::clicked, this, [this, wifi]() {
                if (!wifi.active) connectWifiNetwork(wifi.ssid, wifi.secured);
            });
            lay->addWidget(row);
        }
        if (lay->count() == 0) {
            auto* row = new OobeOptionRow(tr("No Wi-Fi networks found"), false, host);
            row->setEnabled(false);
            lay->addWidget(row);
        }
        lay->addStretch(1);
        net_status_lbl_->setText(!net.nm_running ? tr("NetworkManager is unavailable. Offline installation is available.")
                                 : !net_message_.isEmpty() ? net_message_
                                 : net.wired_connected ? tr("Ethernet connected.") : tr("Network is optional."));
    }

    QString net_message_;
    HostEnvironment host_env_;
    std::vector<DiskInfo> disks_;
    std::vector<DetectedOs> detected_oses_;

    FinnPageStack* stack_ = nullptr;
    QPropertyAnimation page_motion_;
    QWidget* shared_nav_box_ = nullptr;
    OobeCircleNavButton* nav_back_ = nullptr;
    OobeCircleNavButton* nav_next_ = nullptr;
    std::function<void()> open_hub_choice_;
    RecoveryTerminalWindow* terminal_win_ = nullptr;

    int kb_idx_ = 0;
    bool keyboard_selected_ = false;
    QLineEdit* kb_search_ = nullptr;
    QLabel* kb_status_ = nullptr;
    std::vector<WorldKeyboardLayout> world_kb_layouts_;
    LiveXkbKeymapFilter* xkb_filter_ = nullptr;
    OobeProgressiveList* kb_prog_list_ = nullptr;
    std::vector<std::pair<int, OobeOptionRow*>> kb_rows_;

    OobeProgressiveList* net_prog_list_ = nullptr;
    QLabel* net_status_lbl_ = nullptr;



    InstallMode selected_mode_ = InstallMode::CleanErase;
    PartitionTableKind preferred_table_ = PartitionTableKind::GPT;
    bool create_recovery_part_ = true;
    std::vector<OobeOptionRow*> mode_rows_;

    int selected_disk_idx_ = 0;
    std::string selected_partition_path_;
    int resize_gib_ = 40;
    QWidget* target_list_host_ = nullptr;
    QVBoxLayout* target_list_lay_ = nullptr;
    std::vector<OobeOptionRow*> target_rows_;
    std::vector<std::string> target_part_paths_;
    SlimPartitionBar* target_bar_ = nullptr;
    QWidget* clean_opts_host_ = nullptr;
    OobeToggleRow* recovery_part_toggle_row_ = nullptr;
    QWidget* resize_host_ = nullptr;
    QLabel* resize_label_ = nullptr;
    QSlider* resize_slider_ = nullptr;
    QLabel* target_note_lbl_ = nullptr;
    QLabel* target_sub_lbl_ = nullptr;

    void ensureDisksFresh(bool force = false) {
        if (!force && !disks_.empty()) return;
        disks_ = probe_system_disks();
        detected_oses_ = detect_oses(disks_);
    }

    QPointer<FinnPointerOverlay> pointer_overlay_;
    InstallPlan current_plan_;
    bool destructive_confirmed_ = false;
    OobeProgressiveList* review_list_ = nullptr;
    QLabel* review_label_ = nullptr;
    QWidget* review_confirm_host_ = nullptr;
    QVBoxLayout* review_confirm_lay_ = nullptr;

    QLabel* install_step_lbl_ = nullptr;
    QLabel* install_detail_lbl_ = nullptr;
    QLabel* install_sub_lbl_ = nullptr;
    OobeProgressBar* install_bar_ = nullptr;
    const QString installer_;
    bool install_failed_ = false;
    bool install_completed_ = false;
    QString install_error_;
    QuietLink* toggle_log_ = nullptr;
    QPlainTextEdit* install_log_ = nullptr;

    QLabel* complete_icon_lbl_ = nullptr;
    QLabel* complete_title_ = nullptr;
    QLabel* complete_sub_ = nullptr;

    bool du_return_to_target_ = false;
    bool du_busy_ = false;
    int du_selected_disk_ = 0;
    int du_selected_part_ = 0;
    std::uint64_t du_max_mib_ = 0;
    QuietLink* du_create_efi_ = nullptr;
    QuietLink* du_create_apply_ = nullptr;
    QString du_new_fs_ = QStringLiteral("ext4");
    QWidget* du_disk_host_ = nullptr;
    QVBoxLayout* du_disk_lay_ = nullptr;
    std::vector<OobeOptionRow*> du_disk_rows_;
    QWidget* du_list_host_ = nullptr;
    QVBoxLayout* du_list_lay_ = nullptr;
    std::vector<OobeOptionRow*> du_part_rows_;
    std::vector<PartitionInfo> du_parts_;
    std::vector<QuietLink*> du_drive_actions_;
    std::vector<QuietLink*> du_partition_actions_;
    SlimPartitionBar* du_bar_ = nullptr;
    QWidget* du_create_panel_ = nullptr;
    QLabel* du_new_size_lbl_ = nullptr;
    QSlider* du_new_size_slider_ = nullptr;
    QLabel* du_status_ = nullptr;

    int boot_choice_ = 0;
    std::vector<OobeOptionRow*> boot_rows_;
    QLabel* boot_status_ = nullptr;

    QFutureWatcher<QString>* log_jobs_[5]{};
    int log_source_idx_ = 0;
    QPlainTextEdit* logs_edit_ = nullptr;
};

}  // namespace

#ifdef FINN_RECOVERY_TESTS
#include "test_recovery_ui.hpp"
#else
int main(int argc, char** argv) {
    QString initial_page;
    QString screenshot_path;
    QString language;
    bool open_terminal = false;
    for (int i = 1; i < argc; ++i) {
        const QString arg = QString::fromUtf8(argv[i]);
        if (arg == QLatin1String("--version")) {
            std::puts("recovery-mode 2.0.0");
            return 0;
        }
        if (arg == QLatin1String("--language")) {
            language = i + 1 < argc ? QString::fromUtf8(argv[++i]) : QString();
            if (language != QLatin1String("en") && language != QLatin1String("de")) {
                std::fputs("recovery-mode: --language expects en or de\n", stderr);
                return 2;
            }
        } else if (arg == QLatin1String("--page") && i + 1 < argc) {
            initial_page = QString::fromUtf8(argv[++i]);
        } else if (arg == QLatin1String("--screenshot") && i + 1 < argc) {
            screenshot_path = QString::fromUtf8(argv[++i]);
        } else if (arg == QLatin1String("--open-terminal")) {
            open_terminal = true;
        }
    }

    FinnApplication app(argc, argv, QStringLiteral("recovery-mode"));
    RecoveryTranslations translator;
    QFile cmdline(QStringLiteral("/proc/cmdline"));
    const auto bootArgs = cmdline.open(QIODevice::ReadOnly) ? cmdline.readAll() : QByteArray();
    if (german_recovery(language, bootArgs, QLocale::system()) && !translator.installGerman()) {
        std::fputs("recovery-mode: German catalog unavailable, using English\n", stderr);
    }
    RecoveryWindow w;
    if (!initial_page.isEmpty()) w.openPage(initial_page);
    const QString plat = QGuiApplication::platformName();
    if (screenshot_path.isEmpty() &&
        (plat == QLatin1String("eglfs") || plat == QLatin1String("linuxfb"))) {
        w.showFullScreen();
    } else {
        w.resize(1280, 832);
        w.show();
    }
    if (open_terminal) {
        w.openTerminalOverlay();
    }

    if (!screenshot_path.isEmpty()) {
        QTimer::singleShot(350, &w, [&w, screenshot_path]() {
            w.grab().save(screenshot_path);
            QCoreApplication::quit();
        });
    }
    return app.exec();
}

#endif

#include "main.moc"
