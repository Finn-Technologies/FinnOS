#include "darwin/appkit_bridge.hpp"
#include "darwin/appkit_layout.hpp"
#include "darwin/appkit_grid.hpp"
#include "darwin/appkit_path.hpp"
#include "darwin/appkit_toolbar.hpp"
#include "darwin/asset_catalog.hpp"
#include "darwin/carbon_compat.hpp"

#include "common/macos_menu_bar.hpp"
#include "common/paths.hpp"
#include "compat/desktop_entry.hpp"
#include "darwin/compat_symbols.hpp"
#include "darwin/coregraphics.hpp"
#include "darwin/foundation.hpp"
#include "darwin/objc_runtime.hpp"
#include "darwin/main_nib.hpp"

#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <cctype>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <future>
#include <map>
#include <limits>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_set>
#include <vector>

#ifdef FINN_DARWIN_QT6
#include "compat/finn_qt_theme.hpp"
#include "darwin/foundation.hpp"
#include "darwin/plist.hpp"
#include "ui/finn/window.hpp"

#include <QAbstractButton>
#include <QAction>
#include <QCheckBox>
#include <QStyleOptionButton>
#include <QComboBox>
#include <QApplication>
#include <QClipboard>
#include <QColor>
#include <QDateEdit>
#include <QEvent>
#include <QFrame>
#include <QKeyEvent>
#include <QLocale>
#include <QPointer>
#include <QHBoxLayout>
#include <QIcon>
#include <QLabel>
#include <QMenuBar>
#include <QMouseEvent>
#include <QRegion>
#include <QScreen>
#include <QVBoxLayout>
#include <QWindow>
#include <QFileDialog>
#include <QFont>
#include <QFontDatabase>
#include <QGroupBox>
#include <QGraphicsOpacityEffect>
#include <QKeySequence>
#include <QLineEdit>
#include <QValidator>
#include <QMainWindow>
#include <QMenu>
#include <QMenuBar>
#include <QMessageBox>
#include <QPainter>
#include <QPainterPath>
#include <QPixmap>
#include <QPlainTextEdit>
#include <QProgressBar>
#include <QPushButton>
#include <QScrollArea>
#include <QShortcut>
#include <QSignalBlocker>
#include <QSlider>
#include <QSplitter>
#include <QString>
#include <QTabWidget>
#include <QTimer>
#include <QThread>
#include <QToolBar>
#include <QWidget>
#endif

namespace fs = std::filesystem;

namespace finn::darwin {
namespace {

template <typename Fn>
ObjcImp to_imp(Fn fn) {
    ObjcImp out = nullptr;
    static_assert(sizeof(out) == sizeof(fn));
    std::memcpy(&out, &fn, sizeof(out));
    return out;
}

template <typename Fn>
void* to_ptr(Fn fn) {
    void* out = nullptr;
    static_assert(sizeof(out) == sizeof(fn));
    std::memcpy(&out, &fn, sizeof(out));
    return out;
}

using DarwinPoint = drawing::Point;
using DarwinSize = drawing::Size;
using DarwinRect = drawing::Rect;

struct NSViewObj {
    ObjcObject base;
    DarwinRect frame;
    ObjcId superview;
    ObjcId controller;
    double alpha;
    std::vector<ObjcId>* subviews;
    Grid* grid;
    ObjcId target;
    ObjcSel action;
    ObjcId identifier;
    ObjcId delegate;
    std::string* title;
    ObjcId document_view;
    ObjcId layer;
    double min_val;
    double max_val;
    double cur_val;
    std::intptr_t button_state;
    std::intptr_t selected_index;
    unsigned disabled_by_binding;
    std::uintptr_t button_type;
    std::uintptr_t bezel_style;
    bool borderless;
    bool editable;
    bool label;
    bool refuses_first_responder;
    ObjcId placeholder;
    ObjcId formatter;
    bool hidden;
    bool enabled;
    bool has_vscroller;
    bool has_hscroller;
    bool indeterminate;
    bool animating;
    bool wants_layer;
    std::vector<ObjcId>* tracking_areas;
    ObjcId safe_area_guide;
    ObjcId image;
    ObjcId alternate_image;
    ObjcId content_tint_color;
    ObjcId text_color;
    ObjcId font;
    std::int64_t alignment;
    ObjcId menu;
    bool translates_autoresizing;
    std::uint64_t autoresizing_mask;
    ObjcId cell;
    std::uint64_t send_action_on_mask;
    std::int64_t image_position;
    std::string* accessibility_title;
    std::string* key_equivalent;
    std::uint64_t key_equivalent_modifier_mask;
    std::string* tool_tip;
    std::string* accessibility_label;
    std::string* accessibility_help;
    std::vector<ObjcId>* constraints;
    layout::Insets safe_insets;
    float hugging[2];
    float resistance[2];
    bool needs_layout;
    bool draws_background;
#ifdef FINN_DARWIN_QT6
    QWidget* widget;
#else
    void* widget;
#endif
};

struct Box;
void configure_box(Box* box);

struct NSWindowObj {
    ObjcObject base;
    DarwinRect frame;
    DarwinSize requested_size;
    bool layout_queued;
    DarwinSize min_size;
    std::string* title;
    ObjcId content_view;
    ObjcId content_controller;
    ObjcId toolbar;
    std::intptr_t toolbar_style;
    ObjcId window_controller;
    ObjcId delegate;
    bool visible;
    bool close_notified;
    ObjcId background_color;
    std::int64_t level;
    std::uint64_t collection_behavior;
    std::int64_t animation_behavior;
    bool opaque;
    bool movable_by_background;
    bool has_shadow;
    bool ignores_mouse_events;
    bool released_when_closed;
    bool accessibility_element;
    ObjcId first_responder;
#ifdef FINN_DARWIN_QT6
    QMainWindow* window;
    QToolBar* toolbar_widget;
#else
    void* window;
#endif
};

struct NSWindowControllerObj {
    ObjcObject base;
    ObjcId window;
    ObjcId nib_name;
    bool loading;
};

struct NSViewControllerObj {
    ObjcObject base;
    ObjcId view;
    ObjcId represented_object;
    ObjcId identifier;
    ObjcId children;
    ObjcId parent;
    ObjcId title;
    bool loaded;
};

struct NSTableColumnObj {
    ObjcObject base;
    ObjcId identifier;
    std::string* title;
    double width;
};

struct NSTableViewObj {
    ObjcObject base;
    std::vector<ObjcId>* columns;
    ObjcId delegate;
    ObjcId data_source;
    ObjcId background_color;
    bool allows_column_resizing;
    ObjcSel double_action;
    std::int64_t scroll_row;
    bool floats_group_rows;
    ObjcId header_view;
    double intercell_width;
    double intercell_height;
    bool refuses_first_responder;
    std::int64_t style;
};

struct NSLayoutAnchorObj {
    ObjcObject base;
    ObjcId owner;
    std::int64_t attribute;
};

struct NSLayoutConstraintObj {
    ObjcObject base;
    ObjcId first_item;
    std::int64_t first_attribute;
    std::int64_t relation;
    ObjcId second_item;
    std::int64_t second_attribute;
    double multiplier;
    double constant;
    float priority;
    ObjcId owner;
};

struct NSLayoutGuideObj {
    ObjcObject base;
    ObjcId owner;
};

struct NSAppObj {
    ObjcObject base;
    ObjcId delegate;
    ObjcId main_menu;
    ObjcId appearance;
    std::vector<ObjcId>* windows;
};

struct NSMenuObj {
    ObjcObject base;
    std::string* title;
    std::vector<ObjcId>* items;
    ObjcId delegate;
#ifdef FINN_DARWIN_QT6
    QMenu* menu;
#else
    void* menu;
#endif
};

struct NSMenuItemObj {
    ObjcObject base;
    std::string* title;
    std::string* key_equiv;
    ObjcId target;
    ObjcSel action;
    ObjcId submenu;
    bool enabled;
    std::intptr_t tag;
    ObjcId image;
    std::intptr_t preferred_visibility;
    bool is_separator;
    bool validate_action;
#ifdef FINN_DARWIN_QT6
    QAction* qaction;
#else
    void* qaction;
#endif
};

struct NSAlertObj {
    ObjcObject base;
    std::string* message;
    std::string* info;
    std::vector<ObjcId>* buttons;
    ObjcId icon;
    ObjcId delegate;
    bool shows_help;
};

struct NSColorObj {
    ObjcObject base;
    double r, g, b, a;
    enum class Source { Fixed, Label, Accent, Window, SubtleFill, Asset } source;
    std::string* name;
};

struct NSFontObj {
    ObjcObject base;
    std::string* family;
    double size;
    double weight;
};

struct NSImageObj {
    ObjcObject base;
    std::string* path;
    DarwinSize size;
    bool valid;
    std::string* name;
    bool is_template;
    CatalogImage* bitmap;
    std::string* status_source;
    ObjcId description;
};

struct NSBezierPathObj {
    ObjcObject base;
    drawing::Path* geometry;
    double line_width;
};

struct NSTimerObj {
    ObjcObject base;
    double interval;
    ObjcId target;
    ObjcSel selector;
    ObjcId user_info;
    bool repeats;
    bool valid;
    double fire_date;
    bool scheduled;
#ifdef FINN_DARWIN_QT6
    QTimer* qtimer;
#else
    void* qtimer;
#endif
};

struct NSSavePanelObj {
    ObjcObject base;
    std::string* title;
    std::string* default_name;
    std::string* directory;
    std::string* selected_path;
    bool can_choose_files;
    bool can_choose_dirs;
    bool allows_multiple;
};

struct NSPasteboardObj {
    ObjcObject base;
    std::map<std::string, std::string>* entries;
    std::intptr_t change_count;
};

ObjcClass* g_cls_nsapp = nullptr;
ObjcClass* g_cls_nswindow = nullptr;
ObjcClass* g_cls_nswindowcontroller = nullptr;
ObjcClass* g_cls_nsviewcontroller = nullptr;
ObjcClass* g_cls_nsview = nullptr;
ObjcClass* g_cls_nscontrol = nullptr;
ObjcClass* g_cls_nsbutton = nullptr;
ObjcClass* g_cls_nstextfield = nullptr;
ObjcClass* g_cls_nstextview = nullptr;
ObjcClass* g_cls_nsscrollview = nullptr;
ObjcClass* g_cls_nsslider = nullptr;
ObjcClass* g_cls_nsprogress = nullptr;
ObjcClass* g_cls_nsmenu = nullptr;
ObjcClass* g_cls_nsmenuitem = nullptr;
ObjcClass* g_cls_nsalert = nullptr;
ObjcClass* g_cls_nssavepanel = nullptr;
ObjcClass* g_cls_nsopenpanel = nullptr;
ObjcClass* g_cls_nspasteboard = nullptr;
ObjcClass* g_cls_nsworkspace = nullptr;
ObjcClass* g_cls_nscolor = nullptr;
ObjcClass* g_cls_nsfont = nullptr;
ObjcClass* g_cls_nsimage = nullptr;
ObjcClass* g_cls_nstimer = nullptr;

ObjcId g_shared_app = nullptr;
ObjcId g_general_pasteboard = nullptr;
ObjcId g_shared_workspace = nullptr;
ObjcId g_pasteboard_type_string = nullptr;
ObjcId g_app_launched = nullptr;
ObjcId g_window_will_close = nullptr;
ObjcId g_control_text_changed = nullptr;
ObjcId g_text_changed = nullptr;

// Global (screen-top) macOS menu bar is the native place for NSMenu:
// finn-darwin publishes the main-menu tree to the per-pid state file and
// finn-shell renders it. The legacy per-window QMenuBar remains available
// with FINN_DARWIN_WINDOW_MENU=1 (headless captures, debugging), and
// FINN_MACOS_MENU_BAR=0 disables publishing entirely.
bool macos_menu_global_mode() {
    if (const char* e = std::getenv("FINN_MACOS_MENU_BAR"); e && std::string(e) == "0") {
        return false;
    }
    if (const char* e = std::getenv("FINN_DARWIN_WINDOW_MENU"); e && std::string(e) == "1") {
        return false;
    }
    return true;
}

bool macos_menu_publish();
bool macos_menu_unpublish();
bool macos_menu_dispatch(const std::string& path);
std::string macos_menu_serialize_main();
bool macos_menu_publish_status();
bool macos_menu_unpublish_status();
bool macos_menu_dispatch_status(int status_index, const std::string& path);
#ifdef FINN_DARWIN_QT6
bool macos_menu_dispatch_status_button(int status_index);
#endif
ObjcId nsview_window(ObjcId self, ObjcSel);
bool macos_menu_unpublish_popup();
bool macos_menu_dispatch_popup(const std::string& path);

// A nil target uses the responder chain at invocation time. A guest
// may replace an archived selector after its launch delegate runs.
ObjcId menu_target(const NSMenuItemObj& item, ObjcId window = nullptr) {
    if (!item.action) return nullptr;
    if (item.target) return finn_objc_respondsToSelector(item.target, item.action) ? item.target : nullptr;
    if (window) {
        auto* w = reinterpret_cast<NSWindowObj*>(window);
        for (ObjcId candidate : {w->first_responder, w->content_controller, window,
                                 w->window_controller, w->delegate}) {
            if (candidate && finn_objc_respondsToSelector(candidate, item.action)) return candidate;
        }
    }
    if (!g_shared_app) return nullptr;
    auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
    if (app->delegate && finn_objc_respondsToSelector(app->delegate, item.action)) return app->delegate;
    return finn_objc_respondsToSelector(g_shared_app, item.action) ? g_shared_app : nullptr;
}

bool menu_enabled(const NSMenuItemObj& item, ObjcId window = nullptr) {
    return item.enabled && ((!item.validate_action && !window) || item.submenu ||
                            menu_target(item, window));
}

bool invoke_nsmenu_item(ObjcId item_id, ObjcId window = nullptr) {
    auto* item = reinterpret_cast<NSMenuItemObj*>(item_id);
    if (!item || item->is_separator || item->submenu || !item->enabled) return false;
    ObjcId target = menu_target(*item, window);
    if (!target) return false;
    // A handler can present another menu and release the old one.
    finn_objc_retain(item_id);
    objc_send<void>(target, item->action, item_id);
    finn_objc_release(item_id);
    return true;
}

bool view_flipped(ObjcId view) {
    return view && finn_objc_respondsToSelector(view, finn_sel_registerName("isFlipped")) &&
           objc_send_name<signed char>(view, "isFlipped");
}

struct ViewTransform {
    double x = 0, y = 0, direction = 1;
};

ViewTransform transform_to_window(ObjcId view) {
    ViewTransform result;
    for (auto current = view; current;) {
        const auto* v = reinterpret_cast<const NSViewObj*>(current);
        if (view_flipped(current) != view_flipped(v->superview)) {
            result.y = v->frame.size.height - result.y;
            result.direction = -result.direction;
        }
        result.x += v->frame.origin.x;
        result.y += v->frame.origin.y;
        current = v->superview;
    }
    return result;
}

DarwinPoint convert_point(DarwinPoint point, ObjcId source, ObjcId target) {
    const auto from = transform_to_window(source), to = transform_to_window(target);
    return {point.x + from.x - to.x, (from.y + point.y * from.direction - to.y) * to.direction};
}

void send_appkit_notification(ObjcId sender, ObjcId delegate, const char* action, ObjcId name) {
    auto* pool = finn_objc_autoreleasePoolPush();
    auto note = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSNotification")),
        "notificationWithName:object:userInfo:", name, sender, nullptr);
    auto selector = finn_sel_registerName(action);
    if (delegate && finn_objc_respondsToSelector(delegate, selector))
        objc_send<void>(delegate, selector, note);
    auto center = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSNotificationCenter")), "defaultCenter");
    objc_send_name<void>(center, "postNotification:", note);
    finn_objc_autoreleasePoolPop(pool);
}

void notify_window_close(NSWindowObj* win) {
    if (!win || win->close_notified) return;
    win->visible = false;
    win->close_notified = true;
    send_appkit_notification(reinterpret_cast<ObjcId>(win), win->delegate,
                             "windowWillClose:", g_window_will_close);
}

int g_qt_argc = 0;
char** g_qt_argv = nullptr;

#ifdef FINN_DARWIN_QT6
QApplication* g_qapp = nullptr;
std::mutex main_queue_mutex;
QObject* main_queue_target = nullptr;

QApplication* ensure_qapp() {
    if (!g_qapp) {
        if (!QApplication::instance()) {
            g_qapp = new QApplication(g_qt_argc, g_qt_argv);
            // A guest macOS app must look like a native FinnOS app: same live
            // palette, font, Finn widget style and FinnOS window surfaces.
            finn::compat::apply_finn_qt_theme(g_qapp);
        }
    }
    return qobject_cast<QApplication*>(QApplication::instance());
}

void perform_on_main(ObjcId self, ObjcSel, ObjcSel action, ObjcId arg, signed char wait) {
    auto* app = QCoreApplication::instance();
    if (!app || !action || !finn_objc_respondsToSelector(self, action)) {
        std::fprintf(stderr, "finn-darwin: unavailable main-thread selector or event loop\n");
        return;
    }
    // Both arguments must outlive the caller's autorelease pool. The Qt
    // event queue can also discard the functor during shutdown.
    auto hold = [](ObjcId obj) { return std::shared_ptr<ObjcObject>(finn_objc_retain(obj), finn_objc_release); };
    auto send = [receiver = hold(self), argument = hold(arg), action] {
        auto* pool = finn_objc_autoreleasePoolPush();
        objc_send<void>(receiver.get(), action, argument.get());
        finn_objc_autoreleasePoolPop(pool);
    };
    if (wait && app->thread() == QThread::currentThread()) send();
    else QMetaObject::invokeMethod(app, send, wait ? Qt::BlockingQueuedConnection : Qt::QueuedConnection);
}

// A guest can request nested drawing. Keep the painter scoped to the
// current callback so a later color change cannot affect another view.
thread_local QPainter* current_painter = nullptr;
thread_local unsigned graphics_depth = 0;
struct DrawingScope {
    QPainter* previous = current_painter;
    unsigned prior_depth = graphics_depth;
    explicit DrawingScope(QPainter& painter) {
        current_painter = &painter;
        graphics_depth = 0;
    }
    ~DrawingScope() {
        while (graphics_depth) {
            current_painter->restore();
            --graphics_depth;
        }
        current_painter = previous;
        graphics_depth = prior_depth;
    }
};

template<typename Base>
class GuestWidget final : public Base {
public:
    explicit GuestWidget(ObjcId owner) { compat_weak_store(&owner_, owner); }
    ~GuestWidget() override { compat_weak_store(&owner_, nullptr); }

protected:
    void paintEvent(QPaintEvent* event) override {
        Base::paintEvent(event);
        if (!owner_ || !finn_objc_respondsToSelector(owner_, finn_sel_registerName("drawRect:"))) return;
        auto* pool = finn_objc_autoreleasePoolPush();
        QPainter painter(this);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(this->palette().windowText().color());
        painter.setBrush(this->palette().windowText());
        if (!view_flipped(owner_)) {
            painter.translate(0, this->height());
            painter.scale(1, -1);
        }
        DrawingScope drawing(painter);
        const DarwinRect bounds{{0, 0}, {double(this->width()), double(this->height())}};
        objc_send_name<void>(owner_, "drawRect:", bounds);
        finn_objc_autoreleasePoolPop(pool);
    }

    void mousePressEvent(QMouseEvent* e) override {
        clicks_ = 1;
        if (!send_mouse(e, "mouseDown:", 1)) Base::mousePressEvent(e);
    }
    void mouseDoubleClickEvent(QMouseEvent* e) override {
        clicks_ = 2;
        if (!send_mouse(e, "mouseDown:", 1)) e->ignore();
    }
    void mouseReleaseEvent(QMouseEvent* e) override {
        if (!send_mouse(e, "mouseUp:", 2)) Base::mouseReleaseEvent(e);
    }

private:
    bool send_mouse(QMouseEvent* e, const char* selector, int type) {
        if (e->button() != Qt::LeftButton || !owner_ ||
            !finn_objc_respondsToSelector(owner_, finn_sel_registerName(selector))) return false;
        const auto pos = e->position();
        const auto point = convert_point({pos.x(), view_flipped(owner_) ? pos.y() : this->height() - pos.y()},
                                         owner_, nullptr);
        unsigned flags = 0;
        if (e->modifiers() & Qt::ShiftModifier) flags |= 1u << 17;
        if (e->modifiers() & Qt::ControlModifier) flags |= 1u << 18;
        if (e->modifiers() & Qt::AltModifier) flags |= 1u << 19;
        if (e->modifiers() & Qt::MetaModifier) flags |= 1u << 20;
        auto event = make_mouse_event(point.x, point.y, clicks_, type, flags);
        if (!event) return false;
        e->accept();
        objc_send_name<void>(owner_, selector, event);
        finn_objc_release(event);
        return true;
    }

    ObjcId owner_ = nullptr;
    int clicks_ = 1;
};
using GuestView = GuestWidget<QWidget>;
using GuestLabel = GuestWidget<QLabel>;

// Converts macOS bottom-left coordinates into Qt top-left widget geometry.
void sync_qt_geometry(NSViewObj* view, int parent_height) {
    if (!view || !view->widget) return;
    const int x = static_cast<int>(std::lround(view->frame.origin.x));
    const int w = std::max(1, static_cast<int>(std::lround(view->frame.size.width)));
    const int h = std::max(1, static_cast<int>(std::lround(view->frame.size.height)));
    const int origin = static_cast<int>(std::lround(view->frame.origin.y));
    const bool flipped = view_flipped(view->superview);
    const int y = flipped ? origin : std::max(0, parent_height - origin - h);
    view->widget->setGeometry(x, y, w, h);
}

void refresh_view_theme(ObjcId root);

class WindowCloseFilter : public QObject {
public:
    explicit WindowCloseFilter(NSWindowObj* win, QMainWindow* parent) : QObject(parent) {
        compat_weak_store(&owner_, reinterpret_cast<ObjcId>(win));
        connect(&finn::ui::FinnThemeManager::instance(), &finn::ui::FinnThemeManager::themeChanged,
                this, [this, parent] {
            if (!owner_) return;
            parent->setStyleSheet(finn::compat::finn_guest_window_qss() + QStringLiteral("\n") +
                                   finn::compat::finn_guest_chrome_qss());
            refresh_view_theme(reinterpret_cast<NSWindowObj*>(owner_)->content_view);
            refresh_window_toolbar(owner_);
        });
    }
    ~WindowCloseFilter() override { compat_weak_store(&owner_, nullptr); }

protected:
    bool eventFilter(QObject* watched, QEvent* event) override {
        auto* win_ = reinterpret_cast<NSWindowObj*>(owner_);
        if (event->type() == QEvent::Close) notify_window_close(win_);
        return QObject::eventFilter(watched, event);
    }

private:
    ObjcId owner_ = nullptr;
};

// A QMainWindow is kept as the NSWindow host because the AppKit bridge owns a
// real QMenuBar. It is given the same frameless rounded chrome as a native
// FinnWindow: the system title bar is removed, a FinnOS title/icon/control
// pill is drawn in its place, and the surface is masked to the token radius.
class FinnGuestChrome final : public QWidget {
public:
    explicit FinnGuestChrome(QMainWindow* host, QWidget* parent = nullptr)
        : QWidget(parent), host_(host) {
        setObjectName(QStringLiteral("finn_guest_chrome"));
        setFixedHeight(40);
        auto* row = new QHBoxLayout(this);
        row->setContentsMargins(14, 0, 8, 0);
        row->setSpacing(8);

        icon_ = new QLabel(this);
        icon_->setObjectName(QStringLiteral("finn_guest_icon"));
        const QIcon app_icon =
            finn::ui::FinnThemeManager::instance().icon(QStringLiteral("darwin"));
        if (!app_icon.isNull()) icon_->setPixmap(app_icon.pixmap(20, 20));
        row->addWidget(icon_);

        title_ = new QLabel(this);
        title_->setObjectName(QStringLiteral("finn_guest_title"));
        title_->setText(host_ ? host_->windowTitle() : QString());
        row->addWidget(title_);

        // The AppKit bridge owns a real QMenuBar in window-menu mode. In
        // global mode (the default) menus belong to the screen-top menu
        // bar finn-shell renders from the published state file, exactly as
        // on macOS, so the guest chrome carries only title + controls.
        // attach_main_menu_to_window() finds this bar by name when present.
        if (!macos_menu_global_mode()) {
            auto* bar = new QMenuBar(this);
            bar->setObjectName(QStringLiteral("finn_guest_menubar"));
            row->addWidget(bar);
        }
        row->addStretch(1);

        // Use the exact FinnOS window control pill from libfinnui.
        controls_ = new finn::ui::FinnWindowControls(this);
        row->addWidget(controls_);
        connect(controls_, &finn::ui::FinnWindowControls::minimizeRequested,
                host_, &QWidget::showMinimized);
        connect(controls_, &finn::ui::FinnWindowControls::maximizeRequested,
                this, [this] {
                    if (!host_) return;
                    if (host_->isMaximized()) host_->showNormal();
                    else host_->showMaximized();
                });
        connect(controls_, &finn::ui::FinnWindowControls::closeRequested,
                host_, &QWidget::close);
    }

    void set_title(const QString& text) {
        if (title_) title_->setText(text);
    }

protected:
    void mousePressEvent(QMouseEvent*) override {
        if (host_ && host_->window() && host_->window()->windowHandle()) {
            host_->window()->windowHandle()->startSystemMove();
        }
    }

private:
    QMainWindow* host_ = nullptr;
    QLabel* icon_ = nullptr;
    QLabel* title_ = nullptr;
    finn::ui::FinnWindowControls* controls_ = nullptr;
};

// Applies FinnWindow's measured 20px rounded mask to the frameless host.
class RoundedGuestFilter final : public QObject {
public:
    explicit RoundedGuestFilter(QObject* parent = nullptr) : QObject(parent) {}

protected:
    bool eventFilter(QObject* watched, QEvent* event) override {
        if (event->type() == QEvent::Resize || event->type() == QEvent::Show) {
            if (auto* w = qobject_cast<QWidget*>(watched); w && !w->isMaximized()) {
                const QRect r = w->rect();
                constexpr int radius = 20;
                if (!r.isEmpty()) {
                    const int d = 2 * radius;
                    QRegion mask(QRect(r.left() + radius, r.top(), r.width() - d, r.height()));
                    mask |= QRegion(QRect(r.left(), r.top() + radius, r.width(), r.height() - d));
                    mask |= QRegion(QRect(r.left(), r.top(), d, d), QRegion::Ellipse);
                    mask |= QRegion(QRect(r.right() - d + 1, r.top(), d, d), QRegion::Ellipse);
                    mask |= QRegion(QRect(r.left(), r.bottom() - d + 1, d, d), QRegion::Ellipse);
                    mask |= QRegion(QRect(r.right() - d + 1, r.bottom() - d + 1, d, d),
                                    QRegion::Ellipse);
                    w->setMask(mask);
                }
            } else if (auto* w = qobject_cast<QWidget*>(watched); w && w->isMaximized()) {
                w->clearMask();
            }
        }
        return QObject::eventFilter(watched, event);
    }
};

void update_menu_icon(NSMenuItemObj* item);

void attach_menu_action(NSMenuItemObj* item, QAction* action) {
    auto owner = finn_objc_retain(reinterpret_cast<ObjcId>(item));
    item->qaction = action;
    update_menu_icon(item);
    QObject::connect(action, &QObject::destroyed, [owner, item, action] {
        if (item->qaction == action) item->qaction = nullptr;
        finn_objc_release(owner);
    });
}

// A whole-menu rebuild would discard live QAction state on each insertion.
void insert_qt_menu_item(QMenu* qmenu, ObjcId item_id, QAction* before = nullptr) {
    if (!qmenu || !item_id) return;
    auto* item = reinterpret_cast<NSMenuItemObj*>(item_id);
    if (!item) return;
    if (item->is_separator) {
        qmenu->insertSeparator(before);
        return;
    }
    if (item->submenu) {
        auto* sub = reinterpret_cast<NSMenuObj*>(item->submenu);
        const std::string sub_title =
            (sub->title && !sub->title->empty())
                ? *sub->title
                : (item->title ? *item->title : "");
        auto* qsub = new QMenu(QString::fromStdString(sub_title), qmenu);
        qmenu->insertMenu(before, qsub);
        sub->menu = qsub;
        if (sub->items) {
            for (ObjcId child : *sub->items) insert_qt_menu_item(qsub, child);
        }
        return;
    }
    const std::string label = item->title ? *item->title : "";
    auto* act = new QAction(QString::fromStdString(label), qmenu);
    qmenu->insertAction(before, act);
    act->setEnabled(menu_enabled(*item));
    if (item->key_equiv && !item->key_equiv->empty()) {
        act->setShortcut(QKeySequence(QString::fromStdString("Ctrl+" + *item->key_equiv)));
    }
    attach_menu_action(item, act);
    QObject::connect(act, &QAction::triggered, [item_id]() {
        invoke_nsmenu_item(item_id);
    });
}

void populate_qt_menu(QMenu* qmenu, NSMenuObj* nsmenu) {
    if (!qmenu || !nsmenu || !nsmenu->items) return;
    qmenu->clear();
    for (ObjcId item_id : *nsmenu->items) {
        insert_qt_menu_item(qmenu, item_id);
    }
}

void attach_main_menu_to_window(QMainWindow* qwin) {
    if (!qwin || !g_shared_app) return;
    // Global mode: the screen-top bar in finn-shell owns the main menu;
    // building a hidden per-window copy would only churn QActions.
    if (macos_menu_global_mode()) return;
    auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
    if (!app->main_menu) return;
    auto* top_menu = reinterpret_cast<NSMenuObj*>(app->main_menu);
    if (!top_menu->items) return;
    QMenuBar* bar = qwin->findChild<QMenuBar*>(QStringLiteral("finn_guest_menubar"));
    if (!bar) bar = qwin->menuBar();
    bar->clear();
    for (ObjcId item_id : *top_menu->items) {
        auto* item = reinterpret_cast<NSMenuItemObj*>(item_id);
        if (!item) continue;
        if (item->submenu) {
            auto* sub = reinterpret_cast<NSMenuObj*>(item->submenu);
            const std::string title =
                (sub->title && !sub->title->empty())
                    ? *sub->title
                    : (item->title ? *item->title : "Menu");
            QMenu* qm = bar->addMenu(QString::fromStdString(title));
            sub->menu = qm;
            populate_qt_menu(qm, sub);
        } else if (item->title && !item->title->empty()) {
            QAction* act = bar->addAction(QString::fromStdString(*item->title));
            act->setEnabled(menu_enabled(*item));
            attach_menu_action(item, act);
            QObject::connect(act, &QAction::triggered, [item_id]() {
                invoke_nsmenu_item(item_id);
            });
        }
    }
}
// finn-shell writes the action file when a global-menu-bar item is picked;
// poll it on the Qt event loop (one stat per tick, consumed on sight).
// The same tick republishes both menu trees (coalesced inside), which also
// picks up status-button title changes made directly on the button.
void poll_macos_menu_action() {
    // A pick can arrive while the shell has focus and the main menu is
    // hidden. Only this consumer and process teardown remove actions.
    const std::string path = finn::macos_menu_action_path(static_cast<int>(::getpid()));
    std::error_code ec;
    if (fs::exists(path, ec)) {
        std::ifstream in(path);
        if (in) {
            const std::string text{std::istreambuf_iterator<char>(in),
                                   std::istreambuf_iterator<char>()};
            in.close();
            fs::remove(path, ec);
            const auto action = finn::macos_menu::parse_action(text);
            if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
                std::fprintf(stderr,
                             "finn-darwin[status-debug]: menu action consumed parsed=%d pid=%d button=%d status=%d getpid=%d\n",
                             action.has_value() ? 1 : 0, action ? action->pid : -1,
                             action && action->status_button ? 1 : 0,
                             action && action->status ? 1 : 0,
                             static_cast<int>(::getpid()));
            }
            if (action && action->pid == static_cast<int>(::getpid())) {
                if (action->status_button) {
                    macos_menu_dispatch_status_button(action->status_index);
                } else if (action->status) {
                    macos_menu_dispatch_status(action->status_index, action->path);
                } else if (action->popup) {
                    macos_menu_dispatch_popup(action->path);
                } else {
                    macos_menu_dispatch(action->path);
                }
            }
        }
    }
    macos_menu_publish();
    macos_menu_publish_status();
}

void start_macos_menu_action_poller(QApplication* qa) {
    if (!qa || !macos_menu_global_mode()) return;
    auto* timer = new QTimer(qa);
    timer->setInterval(100);
    QObject::connect(timer, &QTimer::timeout, qa, []() { poll_macos_menu_action(); });
    timer->start();
    poll_macos_menu_action();
}
#endif

// --- Global menu bar: NSMenu tree <-> shared wire format ---

std::string g_menu_last_body;
std::uint64_t g_menu_sequence = 0;

macos_menu::Item macos_menu_build_item(ObjcId item_id, int depth,
                                       std::unordered_set<ObjcId>& visiting,
                                       ObjcId window = nullptr) {
    macos_menu::Item out;
    auto* item = reinterpret_cast<NSMenuItemObj*>(item_id);
    if (!item) return out;
    if (item->is_separator) {
        out.separator = true;
        return out;
    }
    out.title = item->title ? *item->title : "";
    out.key_equivalent = item->key_equiv ? *item->key_equiv : "";
    out.enabled = menu_enabled(*item, window);
    if (item->submenu && depth < macos_menu::kMaxDepth &&
        visiting.insert(item_id).second) {
        auto* sub = reinterpret_cast<NSMenuObj*>(item->submenu);
        if (sub->title && !sub->title->empty()) out.title = *sub->title;
        if (sub->items) {
            for (ObjcId child : *sub->items) {
                out.children.push_back(macos_menu_build_item(child, depth + 1, visiting, window));
            }
        }
        visiting.erase(item_id);
    }
    return out;
}

// Top-level entries the menu bar shows: submenu parents always, leaf
// items only with a title (mirrors attach_main_menu_to_window). Builder
// and dispatcher both walk this filtered list so paths stay aligned.
std::vector<ObjcId> macos_menu_top_item_ids() {
    std::vector<ObjcId> out;
    if (!g_shared_app) return out;
    auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
    if (!app->main_menu) return out;
    auto* top = reinterpret_cast<NSMenuObj*>(app->main_menu);
    if (!top->items) return out;
    for (ObjcId item_id : *top->items) {
        auto* item = reinterpret_cast<NSMenuItemObj*>(item_id);
        if (!item || item->is_separator) continue;
        if (item->submenu) {
            out.push_back(item_id);
        } else if (item->title && !item->title->empty()) {
            out.push_back(item_id);
        }
    }
    return out;
}

macos_menu::MenuBar macos_menu_build_main() {
    macos_menu::MenuBar bar;
    bar.pid = static_cast<int>(::getpid());
    std::unordered_set<ObjcId> visiting;
    for (ObjcId item_id : macos_menu_top_item_ids()) {
        bar.items.push_back(macos_menu_build_item(item_id, 0, visiting));
    }
    // App name for the bold first menu: bundle name when known, else the
    // first menu's title (the macOS app menu is named for the app).
    const std::string bundle = main_bundle_path();
    if (!bundle.empty()) {
        const fs::path p(bundle);
        bar.app_name = p.filename().string();
        if (bar.app_name.size() > 4 &&
            bar.app_name.compare(bar.app_name.size() - 4, 4, ".app") == 0) {
            bar.app_name.resize(bar.app_name.size() - 4);
        }
    }
    if (bar.app_name.empty() && !bar.items.empty()) {
        bar.app_name = bar.items[0].title;
    }
    if (bar.app_name.empty()) bar.app_name = "App";
    return bar;
}

bool macos_menu_unpublish() {
    g_menu_last_body.clear();
    std::error_code ec;
    const std::string path =
        finn::macos_menu_state_path(static_cast<int>(::getpid()));
    return fs::remove(path, ec);
}

bool macos_menu_publish() {
    if (!macos_menu_global_mode()) return false;
    macos_menu::MenuBar bar = macos_menu_build_main();
    if (bar.items.empty()) return macos_menu_unpublish();
    // Coalesce: guest apps rebuild menus constantly (validation, addItem
    // storms at startup). Serialize with sequence 0 and skip the disk
    // write entirely when the tree did not change.
    bar.sequence = 0;
    const std::string body = macos_menu::serialize(bar);
    if (body == g_menu_last_body) return true;
    g_menu_last_body = body;
    bar.sequence = ++g_menu_sequence;
    const std::string text = macos_menu::serialize(bar);

    const std::string path =
        finn::macos_menu_state_path(static_cast<int>(::getpid()));
    std::error_code ec;
    fs::create_directories(fs::path(path).parent_path(), ec);
    const std::string tmp = path + ".tmp";
    {
        std::ofstream out(tmp, std::ios::trunc);
        if (!out) return false;
        out << text;
        out.flush();
        if (!out) return false;
    }
    fs::permissions(tmp, fs::perms::owner_read | fs::perms::owner_write |
                             fs::perms::group_read | fs::perms::others_read,
                    fs::perm_options::replace, ec);
    fs::rename(tmp, path, ec);
    return !ec;
}

std::string macos_menu_serialize_main() {
    macos_menu::MenuBar bar = macos_menu_build_main();
    if (bar.items.empty()) return {};
    bar.sequence = ++g_menu_sequence;
    return macos_menu::serialize(bar);
}

// Walks dotted indexes through a menu tree. With filter_top the first
// level is the same filtered top-level list the main-menu serializer used;
// otherwise levels are the raw item arrays (status menus).
bool macos_menu_dispatch_in(ObjcId menu_id, const std::vector<int>& indexes,
                            bool filter_top, ObjcId window = nullptr) {
    if (!menu_id) return false;
    std::vector<ObjcId> top_ids;
    std::vector<ObjcId>* level = nullptr;
    if (filter_top) {
        top_ids = macos_menu_top_item_ids();
        level = &top_ids;
    } else {
        level = reinterpret_cast<NSMenuObj*>(menu_id)->items;
    }
    ObjcId current = nullptr;
    for (std::size_t i = 0; i < indexes.size(); ++i) {
        const int idx = indexes[i];
        if (!level || idx < 0 || static_cast<std::size_t>(idx) >= level->size()) {
            return false;
        }
        current = (*level)[static_cast<std::size_t>(idx)];
        if (i + 1 < indexes.size()) {
            auto* item = reinterpret_cast<NSMenuItemObj*>(current);
            if (!item || !item->enabled || !item->submenu) return false;
            level = reinterpret_cast<NSMenuObj*>(item->submenu)->items;
        }
    }
    return invoke_nsmenu_item(current, window);
}

bool macos_menu_dispatch(const std::string& path) {
    const auto indexes = macos_menu::parse_path(path);
    if (!indexes || !g_shared_app) return false;
    auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
    if (!app->main_menu) return false;
    return macos_menu_dispatch_in(app->main_menu, *indexes, true);
}

// --- NSStatusItem menus ----------------------------------------------------
// Registered by workspace_shims as apps create/configure status items.
// Published in the same screen-top bar (right side) by finn-shell; the
// per-tick poller republishes (coalesced) so button-title changes made
// directly on the status button are picked up without a shim hook.

struct StatusReg {
    ObjcId item = nullptr;
    ObjcId menu = nullptr;
    std::string title;
    bool has_image = false;
    std::string image_path;
};

std::vector<StatusReg> g_status_regs;
std::string g_status_last_body;
std::uint64_t g_status_sequence = 0;

std::vector<StatusReg> macos_status_content_regs() {
    std::vector<StatusReg> out;
    for (const StatusReg& reg : g_status_regs) {
        StatusReg copy = reg;
        if (copy.title.empty() && copy.item) {
            copy.title = darwin_status_item_button_title(copy.item);
        }
        std::string image_path;
        copy.has_image =
            copy.item && darwin_status_item_button_image(copy.item, &image_path);
        copy.image_path = image_path;
        if (copy.menu || !copy.title.empty() || copy.has_image) out.push_back(copy);
    }
    return out;
}

macos_menu::StatusMenuBar macos_menu_build_status() {
    macos_menu::StatusMenuBar bar;
    bar.pid = static_cast<int>(::getpid());
    std::unordered_set<ObjcId> visiting;
    for (const StatusReg& reg : macos_status_content_regs()) {
        macos_menu::StatusMenu menu;
        menu.title = reg.title;
        menu.has_image = reg.has_image;
        menu.image_path = reg.image_path;
        if (reg.menu) {
            auto* m = reinterpret_cast<NSMenuObj*>(reg.menu);
            if (m->items) {
                for (ObjcId item_id : *m->items) {
                    menu.items.push_back(
                        macos_menu_build_item(item_id, 0, visiting));
                }
            }
        }
        bar.menus.push_back(std::move(menu));
    }
    return bar;
}

bool macos_menu_unpublish_status() {
    g_status_last_body.clear();
    std::error_code ec;
    const std::string path =
        finn::macos_status_state_path(static_cast<int>(::getpid()));
    return fs::remove(path, ec);
}

bool macos_menu_publish_status() {
    if (!macos_menu_global_mode()) return false;
    macos_menu::StatusMenuBar bar = macos_menu_build_status();
    if (bar.menus.empty()) return macos_menu_unpublish_status();
    bar.sequence = 0;
    const std::string body = macos_menu::serialize_status(bar);
    if (body == g_status_last_body) return true;
    g_status_last_body = body;
    bar.sequence = ++g_status_sequence;
    const std::string text = macos_menu::serialize_status(bar);

    const std::string path =
        finn::macos_status_state_path(static_cast<int>(::getpid()));
    std::error_code ec;
    fs::create_directories(fs::path(path).parent_path(), ec);
    const std::string tmp = path + ".tmp";
    {
        std::ofstream out(tmp, std::ios::trunc);
        if (!out) return false;
        out << text;
        out.flush();
        if (!out) return false;
    }
    fs::permissions(tmp, fs::perms::owner_read | fs::perms::owner_write |
                             fs::perms::group_read | fs::perms::others_read,
                    fs::perm_options::replace, ec);
    fs::rename(tmp, path, ec);
    return !ec;
}

std::string macos_menu_serialize_status() {
    macos_menu::StatusMenuBar bar = macos_menu_build_status();
    if (bar.menus.empty()) return {};
    bar.sequence = ++g_status_sequence;
    return macos_menu::serialize_status(bar);
}

bool macos_menu_dispatch_status(int status_index, const std::string& path) {
    const auto indexes = macos_menu::parse_path(path);
    if (!indexes) return false;
    const std::vector<StatusReg> regs = macos_status_content_regs();
    if (status_index < 0 || static_cast<std::size_t>(status_index) >= regs.size()) {
        return false;
    }
    return macos_menu_dispatch_in(regs[static_cast<std::size_t>(status_index)].menu,
                                  *indexes, false);
}

// Click on the status button itself (icon-only items have no menu to open):
// fire the button's target/action like an AppKit click would.  Only the
// Qt-backed action poller dispatches button clicks.
#ifdef FINN_DARWIN_QT6
bool macos_menu_dispatch_status_button(int status_index) {
    const std::vector<StatusReg> regs = macos_status_content_regs();
    if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
        std::fprintf(stderr, "finn-darwin[status-debug]: status button dispatch idx=%d regs=%zu\n",
                     status_index, regs.size());
    }
    if (status_index < 0 || static_cast<std::size_t>(status_index) >= regs.size()) {
        return false;
    }
    ObjcId item = regs[static_cast<std::size_t>(status_index)].item;
    if (!item) return false;
    ObjcId button = objc_send_name<ObjcId>(item, "button");
    if (!button) return false;
    auto* view = reinterpret_cast<NSViewObj*>(button);
    if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
        std::fprintf(stderr,
                     "finn-darwin[status-debug]: status button click idx=%d target=%p action=%s\n",
                     status_index, (void*)view->target,
                     view->action ? view->action : "<null>");
    }
    if (view->target && view->action) {
        objc_send<void>(view->target, view->action, button);
        return true;
    }
    return false;
}
#endif

void macos_menu_register_status(ObjcId item, ObjcId menu, const std::string& title) {
    if (!item) return;
    for (StatusReg& reg : g_status_regs) {
        if (reg.item == item) {
            reg.menu = menu;
            if (!title.empty()) reg.title = title;
            else if (reg.title.empty()) reg.title = title;
            return;
        }
    }
    g_status_regs.push_back(StatusReg{item, menu, title, false, ""});
}

// --- Transient popups (popUpMenuPositioningItem: / popUpContextMenu:) ------
// AppKit calls these synchronously and blocks until dismissal; here the
// menu is published asynchronously for finn-shell to show at (x, y) and
// the call returns immediately. The pick comes back through the action
// file (kind 'p') and clears the popup.

ObjcId g_popup_menu = nullptr;
ObjcId g_popup_window = nullptr;
std::string g_popup_text;
std::uint64_t g_popup_sequence = 0;

bool macos_menu_unpublish_popup() {
    auto* menu = g_popup_menu;
    g_popup_menu = nullptr;
    compat_weak_store(&g_popup_window, nullptr);
    g_popup_text.clear();
    std::error_code ec;
    const bool removed = fs::remove(finn::macos_popup_state_path(static_cast<int>(::getpid())), ec);
    finn_objc_release(menu);
    return removed;
}

bool macos_menu_publish_popup(ObjcId menu, ObjcId view, DarwinPoint loc) {
    if (!macos_menu_global_mode() || !menu) return false;
    macos_menu::PopupMenu popup;
    popup.pid = static_cast<int>(::getpid());
    const ObjcId window = view ? nsview_window(view, nullptr) : nullptr;
    auto origin = convert_point(loc, view, nullptr);
#ifdef FINN_DARWIN_QT6
    if (window) {
        auto* widget = reinterpret_cast<NSViewObj*>(view)->widget;
        auto* top = reinterpret_cast<NSWindowObj*>(window)->window;
        if (widget && top && widget->window() == top) {
            // The local Qt offset includes the FinnOS title bar and the
            // guest's layout. Only the shell knows the Wayland frame.
            const auto offset = widget->mapTo(top, QPoint(0, 0));
            origin = {offset.x() + loc.x,
                      offset.y() + (view_flipped(view) ? loc.y : widget->height() - loc.y)};
            popup.window_width = top->width();
            popup.window_height = top->height();
        }
    }
#endif
    if (!std::isfinite(origin.x) || !std::isfinite(origin.y) ||
        std::abs(origin.x) > INT32_MAX || std::abs(origin.y) > INT32_MAX) return false;
    popup.x = static_cast<int>(std::lround(origin.x));
    popup.y = static_cast<int>(std::lround(origin.y));
    std::unordered_set<ObjcId> visiting;
    auto* m = reinterpret_cast<NSMenuObj*>(menu);
    if (m->items) {
        for (ObjcId item_id : *m->items)
            popup.items.push_back(macos_menu_build_item(item_id, 0, visiting, window));
    }
    if (popup.items.empty()) return false;
    // The shell remembers an outside dismissal by sequence. An explicit
    // second presentation of identical items must reopen the popup.
    popup.sequence = g_popup_sequence + 1;
    const std::string text = macos_menu::serialize_popup(popup);
    const auto path = finn::macos_popup_state_path(popup.pid);
    std::error_code ec;
    fs::create_directories(fs::path(path).parent_path(), ec);
    const std::string tmp = path + ".tmp";
    {
        std::ofstream out(tmp, std::ios::trunc);
        if (!out) return false;
        out << text;
        out.flush();
        if (!out) return false;
    }
    fs::permissions(tmp, fs::perms::owner_read | fs::perms::owner_write |
                             fs::perms::group_read | fs::perms::others_read,
                    fs::perm_options::replace, ec);
    fs::rename(tmp, path, ec);
    if (ec) return false;
    // Guest ARC can release a temporary menu as soon as popUp* returns.
    const auto previous = g_popup_menu;
    g_popup_menu = finn_objc_retain(menu);
    compat_weak_store(&g_popup_window, window);
    g_popup_sequence = popup.sequence;
    g_popup_text = text;
    finn_objc_release(previous);
    return true;
}

bool macos_menu_dispatch_popup(const std::string& path) {
    const auto indexes = macos_menu::parse_path(path);
    if (!indexes || !g_popup_menu) return false;
    const auto sequence = g_popup_sequence;
    if (!macos_menu_dispatch_in(g_popup_menu, *indexes, false, g_popup_window)) return false;
    if (sequence == g_popup_sequence) macos_menu_unpublish_popup();
    return true;
}

// --- Destructors ---
void nsview_dtor(ObjcId obj) {
    auto* v = reinterpret_cast<NSViewObj*>(obj);
    delete v->grid;
    finn_objc_release(v->identifier);
    compat_weak_store(&v->delegate, nullptr);
    compat_weak_store(&v->controller, nullptr);
    compat_weak_store(&v->superview, nullptr);
    if (v->subviews) {
        for (ObjcId sub : *v->subviews) finn_objc_release(sub);
        delete v->subviews;
        v->subviews = nullptr;
    }
    delete v->title;
    v->title = nullptr;
    finn_objc_release(v->document_view);
    v->document_view = nullptr;
    finn_objc_release(v->layer);
    v->layer = nullptr;
    if (v->tracking_areas) {
        for (ObjcId area : *v->tracking_areas) finn_objc_release(area);
        delete v->tracking_areas;
        v->tracking_areas = nullptr;
    }
    finn_objc_release(v->safe_area_guide);
    v->safe_area_guide = nullptr;
    finn_objc_release(v->image);
    finn_objc_release(v->alternate_image);
    finn_objc_release(v->content_tint_color);
    finn_objc_release(v->text_color);
    finn_objc_release(v->placeholder);
    finn_objc_release(v->formatter);
    finn_objc_release(v->font);
    finn_objc_release(v->menu);
    finn_objc_release(v->cell);
    v->image = v->alternate_image = v->content_tint_color = v->menu = v->cell = nullptr;
    delete v->key_equivalent;
    delete v->tool_tip;
    delete v->accessibility_label;
    delete v->accessibility_help;
    delete v->accessibility_title;
    v->key_equivalent = v->tool_tip = v->accessibility_label = nullptr;
    v->accessibility_help = v->accessibility_title = nullptr;
    if (v->constraints) {
        for (ObjcId c : *v->constraints) finn_objc_release(c);
        delete v->constraints;
        v->constraints = nullptr;
    }
}

void nswindow_dtor(ObjcId obj) {
    auto* w = reinterpret_cast<NSWindowObj*>(obj);
    if (auto* app = reinterpret_cast<NSAppObj*>(g_shared_app); app && app->windows)
        std::erase(*app->windows, obj);
    compat_weak_store(&w->delegate, nullptr);
    compat_weak_store(&w->window_controller, nullptr);
    attach_toolbar(w->toolbar, nullptr);
    finn_objc_release(w->toolbar);
#ifdef FINN_DARWIN_QT6
    delete w->toolbar_widget;
#endif
    finn_objc_release(w->first_responder);
    delete w->title;
    w->title = nullptr;
    finn_objc_release(w->content_view);
    finn_objc_release(w->content_controller);
    w->content_view = nullptr;
}

void nsmenu_dtor(ObjcId obj) {
    auto* m = reinterpret_cast<NSMenuObj*>(obj);
    delete m->title;
    m->title = nullptr;
    finn_objc_release(m->delegate);
    m->delegate = nullptr;
    if (m->items) {
        for (ObjcId item : *m->items) finn_objc_release(item);
        delete m->items;
        m->items = nullptr;
    }
}

void nsmenuitem_dtor(ObjcId obj) {
    auto* mi = reinterpret_cast<NSMenuItemObj*>(obj);
    compat_weak_store(&mi->target, nullptr);
    delete mi->title;
    delete mi->key_equiv;
    mi->title = nullptr;
    mi->key_equiv = nullptr;
    finn_objc_release(mi->image);
    finn_objc_release(mi->submenu);
    mi->submenu = nullptr;
}

void nsalert_dtor(ObjcId obj) {
    auto* a = reinterpret_cast<NSAlertObj*>(obj);
    delete a->message;
    delete a->info;
    if (a->buttons) for (auto button : *a->buttons) finn_objc_release(button);
    delete a->buttons;
    a->message = nullptr;
    a->info = nullptr;
    a->buttons = nullptr;
    finn_objc_release(a->icon);
    finn_objc_release(a->delegate);
    a->icon = nullptr;
    a->delegate = nullptr;
}

void nsfont_dtor(ObjcId obj) {
    auto* f = reinterpret_cast<NSFontObj*>(obj);
    delete f->family;
    f->family = nullptr;
}

// NSImage names identify live images. Removing the name must not release
// an image still owned by a control, or keep an old status image alive.
std::mutex named_image_lock;
std::map<std::string, ObjcId> named_images;

void forget_image_name(ObjcId obj) {
    auto* image = reinterpret_cast<NSImageObj*>(obj);
    if (!image->name) return;
    auto it = named_images.find(*image->name);
    if (it != named_images.end() && it->second == obj) named_images.erase(it);
}

void nsimage_dtor(ObjcId obj) {
    auto* img = reinterpret_cast<NSImageObj*>(obj);
    delete img->path;
    img->path = nullptr;
    finn_objc_release(img->description);
    delete img->status_source;
    delete img->bitmap;
    img->bitmap = nullptr;
    std::lock_guard lock(named_image_lock);
    forget_image_name(obj);
    delete img->name;
    img->name = nullptr;
}

void nstimer_dtor(ObjcId obj) {
    auto* t = reinterpret_cast<NSTimerObj*>(obj);
#ifdef FINN_DARWIN_QT6
    if (t->qtimer) {
        t->qtimer->stop();
        t->qtimer->deleteLater();
        t->qtimer = nullptr;
    }
#endif
    finn_objc_release(t->target);
    finn_objc_release(t->user_info);
    t->user_info = nullptr;
}

void nssavepanel_dtor(ObjcId obj) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(obj);
    delete p->title;
    delete p->default_name;
    delete p->directory;
    delete p->selected_path;
    p->title = nullptr;
    p->default_name = nullptr;
    p->directory = nullptr;
    p->selected_path = nullptr;
}

void nspasteboard_dtor(ObjcId obj) {
    auto* pb = reinterpret_cast<NSPasteboardObj*>(obj);
    delete pb->entries;
    pb->entries = nullptr;
}

// --- NSApplication ---
ObjcId nsapp_shared(ObjcId, ObjcSel) {
    if (!g_shared_app) {
        auto* a = reinterpret_cast<NSAppObj*>(
            finn_objc_alloc_object(g_cls_nsapp, sizeof(NSAppObj)));
        a->windows = new std::vector<ObjcId>();
        g_shared_app = reinterpret_cast<ObjcId>(a);
#ifdef FINN_DARWIN_QT6
        // A crashed publisher may have used the same pid in an earlier session.
        if (macos_menu_global_mode()) {
            std::error_code ec;
            fs::remove(finn::macos_menu_action_path(static_cast<int>(::getpid())), ec);
        }
        (void)ensure_qapp();
#endif
    }
    return g_shared_app;
}
void nsapp_setDelegate(ObjcId self, ObjcSel, ObjcId del) {
    reinterpret_cast<NSAppObj*>(self)->delegate = del;
}
ObjcId nsapp_delegate(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSAppObj*>(self)->delegate;
}
signed char nsapp_setActivationPolicy(ObjcId, ObjcSel, std::intptr_t) { return 1; }
// NSAppearance is recorded but not applied: FinnOS owns the window theme via
// its live token manager. We do not pretend a guest can override the desktop.
void nsapp_setAppearance(ObjcId self, ObjcSel, ObjcId appearance) {
    reinterpret_cast<NSAppObj*>(self)->appearance = appearance;
}
void nsapp_activateIgnoringOtherApps(ObjcId, ObjcSel, signed char) {}
void nsapp_unhide_without_activation(ObjcId self, ObjcSel) {
    auto* app = reinterpret_cast<NSAppObj*>(self);
    if (!app || !app->windows) return;
    for (ObjcId win_id : *app->windows) {
        auto* w = reinterpret_cast<NSWindowObj*>(win_id);
        // Windows ordered out individually (including hidden helpers)
        // must stay hidden when the application becomes visible.
        if (!w->visible) continue;
#ifdef FINN_DARWIN_QT6
        if (w->window) w->window->show();
#endif
    }
}
void nsapp_setMainMenu(ObjcId self, ObjcSel, ObjcId menu) {
    auto* app = reinterpret_cast<NSAppObj*>(self);
    if (app->main_menu == menu) return;
    finn_objc_retain(menu);
    finn_objc_release(app->main_menu);
    app->main_menu = menu;
#ifdef FINN_DARWIN_QT6
    if (app->windows) {
        for (ObjcId wobj : *app->windows) {
            auto* w = reinterpret_cast<NSWindowObj*>(wobj);
            if (w && w->window) attach_main_menu_to_window(w->window);
        }
    }
#endif
    macos_menu_publish();
}
ObjcId nsapp_mainMenu(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSAppObj*>(self)->main_menu;
}
void nsapp_run(ObjcId self, ObjcSel) {
    auto* app = reinterpret_cast<NSAppObj*>(self);
    send_appkit_notification(self, app->delegate, "applicationDidFinishLaunching:", g_app_launched);
#ifdef FINN_DARWIN_QT6
    if (QApplication* qa = ensure_qapp()) {
        // Menu-bar-only apps may never activate a window, so publish the
        // main menu up front; activation changes then keep the published
        // tree in step with the focused guest window. Status-item menus
        // publish independently of focus (their apps may be windowless).
        macos_menu_publish();
        macos_menu_publish_status();
        start_macos_menu_action_poller(qa);
        QObject::connect(qa, &QGuiApplication::focusWindowChanged, qa,
                         [](QWindow* current) {
                             if (current) macos_menu_publish();
                             else macos_menu_unpublish();
                         });
        QObject::connect(qa, &QApplication::aboutToQuit, qa, []() {
            macos_menu_unpublish();
            macos_menu_unpublish_status();
            macos_menu_unpublish_popup();
        });
        // Limit queued notifications to this run. Destroying the target
        // discards any undelivered calls and wakes their waiting threads.
        {
            QObject target;
            {
                std::lock_guard lock(main_queue_mutex);
                main_queue_target = &target;
            }
            qa->exec();
            std::lock_guard lock(main_queue_mutex);
            main_queue_target = nullptr;
        }
        macos_menu_unpublish();
        macos_menu_unpublish_status();
        macos_menu_unpublish_popup();
        std::error_code ec;
        fs::remove(finn::macos_menu_action_path(static_cast<int>(::getpid())), ec);
        return;
    }
#endif
    std::fprintf(stderr,
                 "finn-darwin: NSApplication run() invoked without Qt6 display backend.\n");
}
void nsapp_terminate(ObjcId, ObjcSel, ObjcId) {
#ifdef FINN_DARWIN_QT6
    if (auto* qa = QApplication::instance()) qa->quit();
#endif
}

// --- NSView ---
void init_view_defaults(NSViewObj* v, DarwinRect frame) {
    v->frame = frame;
    if (!v->subviews) v->subviews = new std::vector<ObjcId>();
    if (!v->title) v->title = new std::string();
    v->min_val = 0.0;
    v->max_val = 100.0;
    v->cur_val = 0.0;
    v->alpha = 1;
    v->editable = true;
    v->hidden = false;
    v->enabled = true;
    v->has_vscroller = false;
    v->has_hscroller = false;
    v->indeterminate = false;
    v->animating = false;
    v->wants_layer = false;
    v->hugging[0] = v->hugging[1] = 250;
    v->resistance[0] = v->resistance[1] = 750;
    v->translates_autoresizing = true;  // AppKit default
}

ObjcId nsview_init(ObjcId self, ObjcSel) {
    // Subclasses build their view hierarchy in the designated initializer
    // even when their caller uses +new or -init.
    return objc_send_name<ObjcId>(self, "initWithFrame:", DarwinRect{});
}

ObjcId nsview_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
#ifdef FINN_DARWIN_QT6
    if (!v->widget) {
        (void)ensure_qapp();
        v->widget = new GuestView(self);
        v->widget->resize(std::max(1, static_cast<int>(frame.size.width)),
                          std::max(1, static_cast<int>(frame.size.height)));
    }
#endif
    return self;
}

// Capture the active controllers before calling guest code. A lifecycle
// callback may add or remove a view while the notification is in flight.
void view_lifecycle(ObjcId root, const char* name) {
    if (!root) return;
    std::vector<ObjcId> pending{root}, controllers;
    for (std::size_t i = 0; i < pending.size(); ++i) {
        const auto* v = reinterpret_cast<NSViewObj*>(pending[i]);
        if (v->controller) controllers.push_back(finn_objc_retain(v->controller));
        if (v->subviews) pending.insert(pending.end(), v->subviews->begin(), v->subviews->end());
    }
    for (auto controller : controllers) {
        objc_send_name<void>(controller, name);
        finn_objc_release(controller);
    }
}

void nsview_removeFromSuperview(ObjcId self, ObjcSel) {
    auto* child = reinterpret_cast<NSViewObj*>(self);
    auto* parent = reinterpret_cast<NSViewObj*>(child->superview);
    if (!parent || !parent->subviews || !std::erase(*parent->subviews, self)) return;
    compat_weak_store(&child->superview, nullptr);
    parent->needs_layout = true;
#ifdef FINN_DARWIN_QT6
    if (child->widget) {
        child->widget->hide();
        child->widget->setParent(nullptr);
    }
#endif
    finn_objc_release(self);
}

void nsview_addSubview(ObjcId self, ObjcSel, ObjcId sub) {
    if (!self || !sub) return;
    for (auto ancestor = self; ancestor; ancestor = reinterpret_cast<NSViewObj*>(ancestor)->superview) {
        if (ancestor == sub) return;
    }
    auto* parent = reinterpret_cast<NSViewObj*>(self);
    auto* child = reinterpret_cast<NSViewObj*>(sub);
    if (child->superview == self) return;
    if (!parent->subviews) parent->subviews = new std::vector<ObjcId>();
    parent->subviews->push_back(finn_objc_retain(sub));
    if (auto* prior = reinterpret_cast<NSViewObj*>(child->superview)) {
        if (prior->subviews && std::erase(*prior->subviews, sub)) finn_objc_release(sub);
    }
    compat_weak_store(&child->superview, self);
    const auto* window = child->controller ? reinterpret_cast<NSWindowObj*>(nsview_window(self, nullptr)) : nullptr;
    const bool appearing = window && window->visible;
    if (appearing) view_lifecycle(sub, "viewWillAppear");
#ifdef FINN_DARWIN_QT6
    if (parent->widget && child->widget) {
        child->widget->setParent(parent->widget);
        sync_qt_geometry(child, std::max(1, parent->widget->height()));
        if (!child->hidden) child->widget->show();
    }
#endif
    if (appearing) view_lifecycle(sub, "viewDidAppear");
}

void nsview_positioned(ObjcId self, ObjcSel sel, ObjcId sub, std::intptr_t order, ObjcId relative) {
    if (!self || !sub || sub == relative) return;
    auto* parent = reinterpret_cast<NSViewObj*>(self);
    auto* child = reinterpret_cast<NSViewObj*>(sub);
    if (relative && reinterpret_cast<NSViewObj*>(relative)->superview != self) return;
    nsview_addSubview(self, sel, sub);
    if (child->superview != self || !parent->subviews) return;
    auto& siblings = *parent->subviews;
    std::erase(siblings, sub);
    auto at = relative ? std::find(siblings.begin(), siblings.end(), relative) :
                         (order < 0 ? siblings.begin() : siblings.end());
    if (relative && at != siblings.end() && order >= 0) ++at;
#ifdef FINN_DARWIN_QT6
    if (child->widget) {
        if (at == siblings.end()) child->widget->raise();
        else if (auto* other = reinterpret_cast<NSViewObj*>(*at)->widget) child->widget->stackUnder(other);
    }
#endif
    siblings.insert(at, sub);
}

ObjcId nsview_subviews(ObjcId self, ObjcSel) {
    const auto* children = reinterpret_cast<NSViewObj*>(self)->subviews;
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray")),
        "arrayWithObjects:count:", children ? children->data() : nullptr,
        children ? children->size() : std::size_t{0});
}

void nsview_setIdentifier(ObjcId self, ObjcSel, ObjcId identifier) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    finn_objc_retain(identifier);
    finn_objc_release(v->identifier);
    v->identifier = identifier;
}
ObjcId nsview_identifier(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->identifier;
}

void nsview_setFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->frame = frame;
#ifdef FINN_DARWIN_QT6
    if (v->widget) {
        const int ph = v->widget->parentWidget() ? v->widget->parentWidget()->height()
                                                 : static_cast<int>(frame.size.height);
        sync_qt_geometry(v, ph);
    }
#endif
    if (v->grid) arrange_grid(self);
}

DarwinRect nsview_frame(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->frame;
}

void nsview_setAlphaValue(ObjcId self, ObjcSel, double alpha) {
    if (!std::isfinite(alpha)) return;
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->alpha = std::clamp(alpha, 0., 1.);
#ifdef FINN_DARWIN_QT6
    if (!v->widget) return;
    auto* opacity = qobject_cast<QGraphicsOpacityEffect*>(v->widget->graphicsEffect());
    if (v->alpha >= 1) {
        if (opacity) v->widget->setGraphicsEffect(nullptr);
    } else {
        if (!opacity) {
            opacity = new QGraphicsOpacityEffect;
            v->widget->setGraphicsEffect(opacity);
        }
        opacity->setOpacity(v->alpha);
    }
#endif
}
double nsview_alphaValue(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->alpha;
}

void nsview_setHidden(ObjcId self, ObjcSel, signed char hidden) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->hidden = (hidden != 0);
#ifdef FINN_DARWIN_QT6
    // Unparented views have no window yet. Showing one would give it
    // an independent top-level Wayland surface.
    if (v->widget && (v->hidden || v->widget->parentWidget())) v->widget->setVisible(!v->hidden);
#endif
}

signed char nsview_isHidden(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->hidden ? 1 : 0;
}

void nsview_setWantsLayer(ObjcId self, ObjcSel, signed char wants) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->wants_layer = (wants != 0);
    if (v->wants_layer && !v->layer) {
        if (ObjcClass* cls = finn_objc_getClass("CALayer")) {
            v->layer = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "layer");
        }
    }
}

signed char nsview_wantsLayer(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->wants_layer ? 1 : 0;
}

ObjcId nsview_layer(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->layer;
}

void nsview_setLayer(ObjcId self, ObjcSel, ObjcId layer) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (v->layer == layer) return;
    finn_objc_retain(layer);
    finn_objc_release(v->layer);
    v->layer = layer;
}

// --- NSControl ---
void nscontrol_setTarget(ObjcId self, ObjcSel, ObjcId target) {
    reinterpret_cast<NSViewObj*>(self)->target = target;
}
ObjcId nscontrol_target(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->target;
}
void nscontrol_setAction(ObjcId self, ObjcSel, ObjcSel action) {
    reinterpret_cast<NSViewObj*>(self)->action = action;
}
ObjcSel nscontrol_action(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->action;
}
signed char nscontrol_sendAction(ObjcId self, ObjcSel, ObjcSel action, ObjcId target) {
    if (!action || !target || !finn_objc_respondsToSelector(target, action)) return 0;
    objc_send<void>(target, action, self);
    return 1;
}
void nscontrol_setEnabled(ObjcId self, ObjcSel, signed char enabled) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->enabled = (enabled != 0);
#ifdef FINN_DARWIN_QT6
    if (v->widget) v->widget->setEnabled(v->enabled && !v->disabled_by_binding);
#endif
}
signed char nscontrol_isEnabled(ObjcId self, ObjcSel) {
    const auto* v = reinterpret_cast<const NSViewObj*>(self);
    return v->enabled && !v->disabled_by_binding;
}

void commit_control_number(ObjcId obj, std::string_view binding, std::intptr_t number) {
    auto numbers = reinterpret_cast<ObjcId>(finn_objc_getClass("NSNumber"));
    auto value = binding == "value"
        ? objc_send_name<ObjcId>(numbers, "numberWithBool:", static_cast<signed char>(number != 0))
        : objc_send_name<ObjcId>(numbers, "numberWithInteger:", number);
    commit_control_binding(obj, binding, value);
    finn_objc_release(value);
}

// --- NSButton ---
ObjcId nsbutton_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->button_state = 0;
    v->button_type = 0;
    v->bezel_style = 1;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* btn = new QPushButton();
    v->widget = btn;
    QObject::connect(btn, &QPushButton::clicked, [self](bool checked) {
        auto* bv = reinterpret_cast<NSViewObj*>(self);
        if (auto* pb = qobject_cast<QPushButton*>(bv->widget)) {
            if (pb->isCheckable()) {
                bv->button_state = checked ? 1 : 0;
                commit_control_number(self, "value", bv->button_state);
            }
        }
        if (bv->target && bv->action) {
            objc_send<void>(bv->target, bv->action, self);
        }
    });
#endif
    return self;
}

#ifdef FINN_DARWIN_QT6
class GuestCheckBox final : public QCheckBox {
public:
    using QCheckBox::QCheckBox;
    int position = 2;
    bool vertical() const { return position == 4 || position == 5; }
    QSize sizeHint() const override {
        if (!vertical()) return QCheckBox::sizeHint();
        return {std::max(fontMetrics().horizontalAdvance(text()), style()->pixelMetric(QStyle::PM_IndicatorWidth, nullptr, this)),
                fontMetrics().height() + 3 + style()->pixelMetric(QStyle::PM_IndicatorHeight, nullptr, this)};
    }

protected:
    bool hitButton(const QPoint& pos) const override {
        return vertical() ? rect().contains(pos) : QCheckBox::hitButton(pos);
    }
    void paintEvent(QPaintEvent* event) override {
        if (!vertical()) return QCheckBox::paintEvent(event);
        QStyleOptionButton opt;
        initStyleOption(&opt);
        QPainter painter(this);
        const int w = style()->pixelMetric(QStyle::PM_IndicatorWidth, &opt, this);
        const int h = style()->pixelMetric(QStyle::PM_IndicatorHeight, &opt, this);
        const int label = fontMetrics().height();
        opt.rect = QRect((width() - w) / 2, position == 4 ? label + 3 : 0, w, h);
        style()->drawPrimitive(QStyle::PE_IndicatorCheckBox, &opt, &painter, this);
        style()->drawItemText(&painter, QRect(0, position == 4 ? 0 : h + 3, width(), label),
                              Qt::AlignCenter, palette(), isEnabled(), text(), QPalette::WindowText);
    }
};
#endif

ObjcId nsbutton_checkbox(ObjcId cls, ObjcSel, ObjcId title, ObjcId target, ObjcSel action) {
    ObjcId obj = finn_objc_alloc_object(reinterpret_cast<ObjcClass*>(cls), sizeof(NSViewObj));
    if (!obj) return nullptr;
    auto* v = reinterpret_cast<NSViewObj*>(obj);
    init_view_defaults(v, {});
    v->button_type = 3;
    *v->title = nsstring_to_utf8(title);
    nscontrol_setTarget(obj, nullptr, target);
    nscontrol_setAction(obj, nullptr, action);
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* checkbox = new GuestCheckBox(QString::fromStdString(*v->title));
    v->widget = checkbox;
    QObject::connect(checkbox, &QCheckBox::clicked, [obj, v](bool checked) {
        v->button_state = checked;
        commit_control_number(obj, "value", v->button_state);
        if (v->target && v->action) objc_send<void>(v->target, v->action, obj);
    });
#endif
    return finn_objc_autorelease(obj);
}

ObjcId nsbutton_buttonWithTitleTargetAction(ObjcId, ObjcSel, ObjcId title,
                                            ObjcId target, ObjcSel action) {
    ObjcId btn = finn_objc_alloc_object(g_cls_nsbutton, sizeof(NSViewObj));
    nsbutton_initWithFrame(btn, nullptr, {{0, 0}, {120, 32}});
    objc_send_name<void>(btn, "setTitle:", title);
    nscontrol_setTarget(btn, nullptr, target);
    nscontrol_setAction(btn, nullptr, action);
#ifdef FINN_DARWIN_QT6
    if (auto* button = qobject_cast<QPushButton*>(reinterpret_cast<NSViewObj*>(btn)->widget);
        button && button->text().size() == 1)
        button->setStyleSheet(QStringLiteral("QPushButton { padding: 3px 6px; }"));
#endif
    return btn;
}

void nsbutton_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    const std::string text = nsstring_to_utf8(title);
    if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
        std::fprintf(stderr, "finn-darwin[status-debug]: button setTitle: '%s'\n",
                     text.c_str());
    }
    if (!v->title) v->title = new std::string();
    *v->title = text;
#ifdef FINN_DARWIN_QT6
    if (auto* btn = qobject_cast<QAbstractButton*>(v->widget)) {
        btn->setText(QString::fromStdString(text));
    }
#endif
}

ObjcId nsbutton_title(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    return nsstring_from_utf8(v->title ? *v->title : "");
}

// Status-bar buttons commonly carry a clock in an attributed title. The
// bridge keeps the plain string (attributes have no rendering here) and
// synthesizes an NSAttributedString on read, so -title and
// -attributedTitle stay consistent like on AppKit.
void nsbutton_setAttributedTitle(ObjcId self, ObjcSel, ObjcId attr) {
    if (!attr) { nsbutton_setTitle(self, nullptr, nullptr); return; }
    ObjcId str = finn_objc_respondsToSelector(attr, finn_sel_registerName("string"))
                     ? objc_send_name<ObjcId>(attr, "string")
                     : attr;
    nsbutton_setTitle(self, nullptr, str);
}

ObjcId nsbutton_attributedTitle(ObjcId self, ObjcSel) {
    ObjcClass* cls = finn_objc_getClass("NSAttributedString");
    if (!cls) return nullptr;
    ObjcId title = nsbutton_title(self, nullptr);
    return objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "alloc"),
        "initWithString:", title);
}

void nsbutton_setButtonType(ObjcId self, ObjcSel, std::uintptr_t btype) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->button_type = btype;
#ifdef FINN_DARWIN_QT6
    if (auto* btn = qobject_cast<QAbstractButton*>(v->widget)) {
        // PushOnPushOff=1, Toggle=2, Switch=3, Radio=4
        const bool checkable = (btype >= 1 && btype <= 4);
        btn->setCheckable(checkable);
        if (checkable) btn->setChecked(v->button_state != 0);
    }
#endif
}

std::uintptr_t nsbutton_buttonType(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->button_type;
}

void nsbutton_setState(ObjcId self, ObjcSel, std::intptr_t st) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->button_state = std::clamp<std::intptr_t>(st, -1, 1);
#ifdef FINN_DARWIN_QT6
    if (auto* btn = qobject_cast<QAbstractButton*>(v->widget)) {
        if (btn->isCheckable()) btn->setChecked(st != 0);
    }
#endif
}

std::intptr_t nsbutton_state(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->button_state;
}

void nsbutton_setBezelStyle(ObjcId self, ObjcSel, std::uintptr_t style) {
    auto* view = reinterpret_cast<NSViewObj*>(self);
    view->bezel_style = style;
    // A help glyph should keep its width when its row includes an editor.
    if (style == 9) view->hugging[0] = 751;
#ifdef FINN_DARWIN_QT6
    if (auto* button = qobject_cast<QPushButton*>(view->widget);
        button && view->title && view->title->empty()) {
        const bool help = style == 9;
        button->setText(help ? QStringLiteral("?") : QString());
        button->setAccessibleName(help ? QApplication::translate("QDialogButtonBox", "Help") : QString());
        button->setStyleSheet(help ? QStringLiteral("QPushButton { padding: 0 3px; }") : QString());
    }
#endif
}

std::uintptr_t nsbutton_bezelStyle(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->bezel_style;
}

void nsbutton_performClick(ObjcId self, ObjcSel, ObjcId) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (!nscontrol_isEnabled(self, nullptr)) return;
    if (v->button_type >= 1 && v->button_type <= 4) {
        v->button_state = (v->button_state == 0) ? 1 : 0;
        commit_control_number(self, "value", v->button_state);
#ifdef FINN_DARWIN_QT6
        if (auto* btn = qobject_cast<QAbstractButton*>(v->widget)) {
            btn->setChecked(v->button_state != 0);
        }
#endif
    }
    if (v->target && v->action) {
        objc_send<void>(v->target, v->action, self);
    }
}

// --- NSTextField ---
ObjcId init_text_field(ObjcId self, DarwinRect frame, [[maybe_unused]] bool multiline) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->editable = !v->label;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    if (v->label) {
        auto* label = new GuestLabel(self);
        label->setTextFormat(Qt::PlainText);
        v->widget = label;
        return self;
    }
    if (multiline) {
        v->widget = new QPlainTextEdit;
        return self;
    }
    auto* edit = new QLineEdit();
    v->widget = edit;
    QObject::connect(edit, &QLineEdit::textEdited, [self](const QString& text) {
        auto value = nsstring_from_utf8(text.toStdString());
        commit_control_binding(self, "value", value);
        finn_objc_release(value);
        send_appkit_notification(self, reinterpret_cast<NSViewObj*>(self)->delegate,
                                 "controlTextDidChange:", g_control_text_changed);
    });
    QObject::connect(edit, &QLineEdit::returnPressed, [self]() {
        auto* field = reinterpret_cast<NSViewObj*>(self);
        if (field->enabled && field->target && field->action)
            objc_send<void>(field->target, field->action, self);
    });
#endif
    return self;
}

ObjcId nstextfield_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    return init_text_field(self, frame, false);
}

ObjcId nstextfield_with_string(ObjcId cls, ObjcId text, bool label) {
    auto* type = cls ? reinterpret_cast<ObjcClass*>(cls) : g_cls_nstextfield;
    auto tf = finn_objc_alloc_object(type);
    if (!tf) return nullptr;
    reinterpret_cast<NSViewObj*>(tf)->label = label;
    tf = objc_send_name<ObjcId>(tf, "initWithFrame:", DarwinRect{{0, 0}, {220, 24}});
    if (tf) objc_send_name<void>(tf, "setStringValue:", text);
    return tf;
}

ObjcId nstextfield_labelWithString(ObjcId cls, ObjcSel, ObjcId text) {
    return nstextfield_with_string(cls, text, true);
}

ObjcId nstextfield_textFieldWithString(ObjcId cls, ObjcSel, ObjcId text) {
    return nstextfield_with_string(cls, text, false);
}

void nstextfield_setPlaceholder(ObjcId self, ObjcSel, ObjcId text) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    auto old = v->placeholder;
    v->placeholder = finn_objc_retain(text);
    finn_objc_release(old);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QLineEdit*>(v->widget))
        edit->setPlaceholderText(QString::fromStdString(nsstring_to_utf8(text)));
#endif
}

void nstextfield_refuse_focus(ObjcId self, ObjcSel, signed char refuse) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->refuses_first_responder = refuse != 0;
#ifdef FINN_DARWIN_QT6
    if (v->widget && !v->label) v->widget->setFocusPolicy(refuse ? Qt::ClickFocus : Qt::StrongFocus);
#endif
}

void nstextfield_setStringValue(ObjcId self, ObjcSel, ObjcId text) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    const std::string s = nsstring_to_utf8(text);
    if (!v->title) v->title = new std::string();
    *v->title = s;
#ifdef FINN_DARWIN_QT6
    if (auto* le = qobject_cast<QLineEdit*>(v->widget)) {
        // A binding can echo an edit synchronously. Preserve the insertion point.
        auto value = QString::fromStdString(s);
        if (le->text() != value) le->setText(value);
    } else if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        edit->setPlainText(QString::fromStdString(s));
    } else if (auto* lbl = qobject_cast<QLabel*>(v->widget)) {
        lbl->setText(QString::fromStdString(s));
    }
#endif
}

ObjcId text_formatter(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->formatter;
}

#ifdef FINN_DARWIN_QT6
class FieldValidator final : public QValidator {
public:
    FieldValidator(ObjcId owner, QLineEdit* edit) : QValidator(edit), field(owner) {}
    State validate(QString& input, int&) const override {
        // awakeFromNib can reconfigure the formatter after attachment.
        auto* formatter = text_formatter(field, nullptr);
        if (!finn_objc_isKindOfClass(formatter, finn_objc_getClass("NSNumberFormatter")) ||
            objc_send_name<signed char>(formatter, "allowsFloats")) return Acceptable;
        if (input.isEmpty() || input == "+" || input == "-") return Intermediate;
        bool valid = false;
        input.toLongLong(&valid);
        return valid ? Acceptable : Invalid;
    }
private:
    ObjcId field;
};
#endif

void set_text_formatter(ObjcId self, ObjcSel, ObjcId formatter) {
    auto* view = reinterpret_cast<NSViewObj*>(self);
    if (view->formatter == formatter) return;
    auto* previous = view->formatter;
    view->formatter = finn_objc_retain(formatter);
    finn_objc_release(previous);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QLineEdit*>(view->widget); edit && !edit->validator())
        edit->setValidator(new FieldValidator(self, edit));
#endif
}

void nstextfield_setObjectValue(ObjcId self, ObjcSel, ObjcId obj) {
    if (auto* formatter = text_formatter(self, nullptr); formatter && obj) {
        if (auto* converted = objc_send_name<ObjcId>(formatter, "stringForObjectValue:", obj)) {
            nstextfield_setStringValue(self, nullptr, converted);
            return;
        }
    }
    ObjcId text = obj ? objc_send_name<ObjcId>(obj, "description") : nullptr;
    nstextfield_setStringValue(self, nullptr, text);
}

void nstextfield_setIntegerValue(ObjcId self, ObjcSel, std::intptr_t value) {
    if (text_formatter(self, nullptr)) {
        auto* cls = reinterpret_cast<ObjcId>(finn_objc_getClass("NSNumber"));
        auto* number = objc_send_name<ObjcId>(cls, "numberWithInteger:", value);
        nstextfield_setObjectValue(self, nullptr, number);
        finn_objc_release(number);
        return;
    }
    auto text = nsstring_from_utf8(std::to_string(value));
    nstextfield_setStringValue(self, nullptr, text);
    finn_objc_release(text);
}

void nstextfield_setIntValue(ObjcId self, ObjcSel sel, int value) {
    nstextfield_setIntegerValue(self, sel, value);
}

void nstextfield_setAlignment(ObjcId self, ObjcSel, std::int64_t value) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->alignment = value;
#ifdef FINN_DARWIN_QT6
    using Alignment = layout::TextAlignment;
    const auto kind = static_cast<Alignment>(value);
    const auto align = kind == Alignment::center ? Qt::AlignHCenter :
                       kind == Alignment::right ? Qt::AlignRight :
                       kind == Alignment::justified ? Qt::AlignJustify : Qt::AlignLeft;
    if (auto* label = qobject_cast<QLabel*>(v->widget)) label->setAlignment(align | Qt::AlignVCenter);
    if (auto* edit = qobject_cast<QLineEdit*>(v->widget)) edit->setAlignment(align | Qt::AlignVCenter);
    if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        auto option = edit->document()->defaultTextOption();
        option.setAlignment(align);
        edit->document()->setDefaultTextOption(option);
    }
#endif
}
std::int64_t nstextfield_alignment(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->alignment;
}
#ifdef FINN_DARWIN_QT6
QColor resolved_color(const NSColorObj& color);
#endif
void nstextfield_setTextColor(ObjcId self, ObjcSel, ObjcId value) {
    if (value && !finn_objc_isKindOfClass(value, g_cls_nscolor)) return;
    auto* v = reinterpret_cast<NSViewObj*>(self);
    finn_objc_retain(value);
    finn_objc_release(v->text_color);
    v->text_color = value;
#ifdef FINN_DARWIN_QT6
    if (!v->widget) return;
    QPalette p = v->widget->palette();
    const auto role = v->widget->foregroundRole();
    if (auto* color = reinterpret_cast<NSColorObj*>(value))
        p.setColor(role, resolved_color(*color));
    else p.setColor(role, QApplication::palette().color(role));
    v->widget->setPalette(p);
    // A parent style sheet overrides the palette on a QLabel.
    if (auto* label = qobject_cast<QLabel*>(v->widget)) {
        label->setStyleSheet(value ? QStringLiteral("color: %1;").arg(p.color(role).name(QColor::HexArgb))
                                   : QString());
    }
#endif
}
ObjcId nstextfield_textColor(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->text_color;
}

ObjcId nstextfield_stringValue(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
#ifdef FINN_DARWIN_QT6
    if (auto* le = qobject_cast<QLineEdit*>(v->widget)) {
        return nsstring_from_utf8(le->text().toStdString());
    }
    if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        return nsstring_from_utf8(edit->toPlainText().toStdString());
    }
    if (auto* lbl = qobject_cast<QLabel*>(v->widget)) {
        return nsstring_from_utf8(lbl->text().toStdString());
    }
#endif
    return nsstring_from_utf8(v->title ? *v->title : "");
}

std::intptr_t nstextfield_integerValue(ObjcId self, ObjcSel) {
    auto value = nstextfield_stringValue(self, nullptr);
    auto number = objc_send_name<std::intptr_t>(value, "integerValue");
    finn_objc_release(value);
    return number;
}

void nstextfield_setEditable(ObjcId self, ObjcSel, signed char editable) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->editable = (editable != 0);
#ifdef FINN_DARWIN_QT6
    if (auto* le = qobject_cast<QLineEdit*>(v->widget)) {
        le->setReadOnly(!v->editable);
    } else if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        edit->setReadOnly(!v->editable);
    }
#endif
}

signed char nstextfield_isEditable(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->editable ? 1 : 0;
}

// --- NSTextView -> QPlainTextEdit ---
void nstextview_setDelegate(ObjcId self, ObjcSel, ObjcId delegate) {
    compat_weak_store(&reinterpret_cast<NSViewObj*>(self)->delegate, delegate);
}
ObjcId nstextview_delegate(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->delegate;
}

void nstextview_setFont(ObjcId self, ObjcSel, ObjcId font) {
    if (!finn_objc_isKindOfClass(font, g_cls_nsfont)) return;
    auto* v = reinterpret_cast<NSViewObj*>(self);
    finn_objc_retain(font);
    finn_objc_release(v->font);
    v->font = font;
#ifdef FINN_DARWIN_QT6
    if (!v->widget) return;
    auto* f = reinterpret_cast<NSFontObj*>(font);
    if (!f->family) return;
    QFont qfont(QString::fromStdString(*f->family));
    // One Cocoa point maps to a logical pixel before Wayland output scaling.
    if (f->size > 0 && f->size <= 4096) qfont.setPixelSize(std::max(1, qRound(f->size)));
    qfont.setWeight(f->weight >= 0.4 ? QFont::Bold : f->weight >= 0.3 ? QFont::DemiBold :
                    f->weight >= 0.23 ? QFont::Medium : QFont::Normal);
    v->widget->setFont(qfont);
#endif
}
ObjcId nstextview_font(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->font;
}

ObjcId nstextview_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* edit = new QPlainTextEdit();
    edit->resize(std::max(1, static_cast<int>(frame.size.width)),
                 std::max(1, static_cast<int>(frame.size.height)));
    v->widget = edit;
    QObject::connect(edit, &QPlainTextEdit::textChanged, edit, [self] {
        send_appkit_notification(self, reinterpret_cast<NSViewObj*>(self)->delegate,
                                 "textDidChange:", g_text_changed);
    });
#endif
    return self;
}

void nstextview_setString(ObjcId self, ObjcSel, ObjcId text) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    const std::string s = nsstring_to_utf8(text);
    if (!v->title) v->title = new std::string();
    *v->title = s;
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        // A delegate can update another text view during an edit. Programmatic
        // replacement must not feed another user edit back into that delegate.
        const QSignalBlocker block(edit);
        edit->setPlainText(QString::fromStdString(s));
    }
#endif
}

ObjcId nstextview_string(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        return nsstring_from_utf8(edit->toPlainText().toStdString());
    }
#endif
    return nsstring_from_utf8(v->title ? *v->title : "");
}

void nstextview_setEditable(ObjcId self, ObjcSel, signed char editable) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->editable = (editable != 0);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QPlainTextEdit*>(v->widget)) {
        edit->setReadOnly(!v->editable);
    }
#endif
}

// --- NSScrollView -> QScrollArea ---
ObjcId nsscrollview_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->has_vscroller = true;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* area = new QScrollArea();
    area->setWidgetResizable(true);
    area->resize(std::max(1, static_cast<int>(frame.size.width)),
                 std::max(1, static_cast<int>(frame.size.height)));
    v->widget = area;
#endif
    return self;
}

void nsscrollview_setDocumentView(ObjcId self, ObjcSel, ObjcId doc) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (v->document_view != doc) {
        finn_objc_retain(doc);
        finn_objc_release(v->document_view);
        v->document_view = doc;
    }
#ifdef FINN_DARWIN_QT6
    if (auto* area = qobject_cast<QScrollArea*>(v->widget)) {
        auto* dv = reinterpret_cast<NSViewObj*>(doc);
        if (dv && dv->widget) area->setWidget(dv->widget);
    }
#endif
}

ObjcId nsscrollview_documentView(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->document_view;
}

void nsscrollview_setHasVScroller(ObjcId self, ObjcSel, signed char flag) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->has_vscroller = (flag != 0);
#ifdef FINN_DARWIN_QT6
    if (auto* area = qobject_cast<QScrollArea*>(v->widget)) {
        area->setVerticalScrollBarPolicy(v->has_vscroller ? Qt::ScrollBarAsNeeded
                                                          : Qt::ScrollBarAlwaysOff);
    }
#endif
}

signed char nsscrollview_hasVScroller(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->has_vscroller ? 1 : 0;
}

void nsscrollview_setHasHScroller(ObjcId self, ObjcSel, signed char flag) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->has_hscroller = (flag != 0);
#ifdef FINN_DARWIN_QT6
    if (auto* area = qobject_cast<QScrollArea*>(v->widget)) {
        area->setHorizontalScrollBarPolicy(v->has_hscroller ? Qt::ScrollBarAsNeeded
                                                            : Qt::ScrollBarAlwaysOff);
    }
#endif
}

// --- NSSlider -> QSlider ---
#ifdef FINN_DARWIN_QT6
void sync_qt_slider(NSViewObj* v) {
    if (auto* sl = qobject_cast<QSlider*>(v->widget)) {
        sl->blockSignals(true);
        sl->setRange(0, 1000);
        const double span = v->max_val - v->min_val;
        const double norm = (span > 0.0) ? std::clamp((v->cur_val - v->min_val) / span, 0.0, 1.0) : 0.0;
        sl->setValue(static_cast<int>(std::lround(norm * 1000.0)));
        sl->blockSignals(false);
    }
}
#endif

ObjcId nsslider_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->min_val = 0.0;
    v->max_val = 100.0;
    v->cur_val = 0.0;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* sl = new QSlider(Qt::Horizontal);
    sl->setRange(0, 1000);
    v->widget = sl;
    QObject::connect(sl, &QSlider::valueChanged, [self](int pos) {
        auto* sv = reinterpret_cast<NSViewObj*>(self);
        sv->cur_val = sv->min_val + (sv->max_val - sv->min_val) * (static_cast<double>(pos) / 1000.0);
        if (sv->target && sv->action) {
            objc_send<void>(sv->target, sv->action, self);
        }
    });
#endif
    return self;
}

ObjcId nsslider_factory(ObjcId, ObjcSel, double val, double min_v, double max_v,
                        ObjcId target, ObjcSel action) {
    ObjcId sl = finn_objc_alloc_object(g_cls_nsslider, sizeof(NSViewObj));
    nsslider_initWithFrame(sl, nullptr, {{0, 0}, {160, 24}});
    auto* v = reinterpret_cast<NSViewObj*>(sl);
    v->min_val = min_v;
    v->max_val = max_v;
    v->cur_val = std::clamp(val, min_v, max_v);
    v->target = target;
    v->action = action;
#ifdef FINN_DARWIN_QT6
    sync_qt_slider(v);
#endif
    return sl;
}

void nsslider_setMinValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->min_val = val;
#ifdef FINN_DARWIN_QT6
    sync_qt_slider(v);
#endif
}
double nsslider_minValue(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->min_val;
}
void nsslider_setMaxValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->max_val = val;
#ifdef FINN_DARWIN_QT6
    sync_qt_slider(v);
#endif
}
double nsslider_maxValue(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->max_val;
}
void nsslider_setDoubleValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->cur_val = (v->max_val >= v->min_val) ? std::clamp(val, v->min_val, v->max_val) : val;
#ifdef FINN_DARWIN_QT6
    sync_qt_slider(v);
#endif
}
double nsslider_doubleValue(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->cur_val;
}
void nsslider_setFloatValue(ObjcId self, ObjcSel sel, float val) {
    nsslider_setDoubleValue(self, sel, static_cast<double>(val));
}
float nsslider_floatValue(ObjcId self, ObjcSel) {
    return static_cast<float>(reinterpret_cast<const NSViewObj*>(self)->cur_val);
}
void nsslider_setIntValue(ObjcId self, ObjcSel sel, int val) {
    nsslider_setDoubleValue(self, sel, static_cast<double>(val));
}
int nsslider_intValue(ObjcId self, ObjcSel) {
    return static_cast<int>(std::lround(reinterpret_cast<const NSViewObj*>(self)->cur_val));
}

// --- NSProgressIndicator -> QProgressBar ---
#ifdef FINN_DARWIN_QT6
void sync_qt_progress(NSViewObj* v) {
    if (auto* pb = qobject_cast<QProgressBar*>(v->widget)) {
        if (v->indeterminate && v->animating) {
            pb->setRange(0, 0);
        } else {
            pb->setRange(0, 1000);
            const double span = v->max_val - v->min_val;
            const double norm = (span > 0.0) ? std::clamp((v->cur_val - v->min_val) / span, 0.0, 1.0) : 0.0;
            pb->setValue(static_cast<int>(std::lround(norm * 1000.0)));
        }
    }
}
#endif

ObjcId nsprogress_initWithFrame(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->min_val = 0.0;
    v->max_val = 100.0;
    v->cur_val = 0.0;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* pb = new QProgressBar();
    pb->setTextVisible(false);
    pb->setRange(0, 1000);
    v->widget = pb;
#endif
    return self;
}

void nsprogress_setMinValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->min_val = val;
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}
void nsprogress_setMaxValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->max_val = val;
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}
void nsprogress_setDoubleValue(ObjcId self, ObjcSel, double val) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->cur_val = val;
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}
void nsprogress_setIndeterminate(ObjcId self, ObjcSel, signed char flag) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->indeterminate = (flag != 0);
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}
signed char nsprogress_isIndeterminate(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSViewObj*>(self)->indeterminate ? 1 : 0;
}
void nsprogress_startAnimation(ObjcId self, ObjcSel, ObjcId) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->animating = true;
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}
void nsprogress_stopAnimation(ObjcId self, ObjcSel, ObjcId) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->animating = false;
#ifdef FINN_DARWIN_QT6
    sync_qt_progress(v);
#endif
}

// --- NSMenu & NSMenuItem -> QMenuBar / QMenu / QAction ---
ObjcId nsmenuitem_initWithTitle(ObjcId self, ObjcSel, ObjcId title, ObjcSel action, ObjcId key_eq) {
    auto* mi = reinterpret_cast<NSMenuItemObj*>(self);
    if (!mi->title) mi->title = new std::string();
    if (!mi->key_equiv) mi->key_equiv = new std::string();
    *mi->title = nsstring_to_utf8(title);
    *mi->key_equiv = nsstring_to_utf8(key_eq);
    mi->action = action;
    mi->enabled = true;
    mi->is_separator = false;
    return self;
}

ObjcId nsmenuitem_init(ObjcId self, ObjcSel) {
    return nsmenuitem_initWithTitle(self, nullptr, nullptr, nullptr, nullptr);
}

ObjcId nsmenuitem_separatorItem(ObjcId, ObjcSel) {
    ObjcId item = finn_objc_alloc_object(g_cls_nsmenuitem, sizeof(NSMenuItemObj));
    nsmenuitem_init(item, nullptr);
    reinterpret_cast<NSMenuItemObj*>(item)->is_separator = true;
    return item;
}

void nsmenuitem_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* mi = reinterpret_cast<NSMenuItemObj*>(self);
    if (!mi->title) mi->title = new std::string();
    *mi->title = nsstring_to_utf8(title);
#ifdef FINN_DARWIN_QT6
    if (mi->qaction) mi->qaction->setText(QString::fromStdString(*mi->title));
#endif
    macos_menu_publish();
}
ObjcId nsmenuitem_title(ObjcId self, ObjcSel) {
    auto* mi = reinterpret_cast<const NSMenuItemObj*>(self);
    return nsstring_from_utf8(mi->title ? *mi->title : "");
}
void menu_item_changed([[maybe_unused]] NSMenuItemObj* item) {
#ifdef FINN_DARWIN_QT6
    if (item->qaction) item->qaction->setEnabled(menu_enabled(*item));
#endif
    macos_menu_publish();
}
void nsmenuitem_setTarget(ObjcId self, ObjcSel, ObjcId target) {
    auto* item = reinterpret_cast<NSMenuItemObj*>(self);
    compat_weak_store(&item->target, target);
    if (item->validate_action) menu_item_changed(item);
}
ObjcId nsmenuitem_target(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSMenuItemObj*>(self)->target;
}
void nsmenuitem_setAction(ObjcId self, ObjcSel, ObjcSel action) {
    auto* item = reinterpret_cast<NSMenuItemObj*>(self);
    item->action = action;
    if (item->validate_action) menu_item_changed(item);
}
ObjcSel nsmenuitem_action(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSMenuItemObj*>(self)->action;
}
void nsmenuitem_setSubmenu(ObjcId self, ObjcSel, ObjcId submenu) {
    auto* mi = reinterpret_cast<NSMenuItemObj*>(self);
    if (mi->submenu == submenu) return;
    finn_objc_retain(submenu);
    finn_objc_release(mi->submenu);
    mi->submenu = submenu;
    macos_menu_publish();
}
ObjcId nsmenuitem_submenu(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSMenuItemObj*>(self)->submenu;
}
ObjcId nsmenuitem_keyEquivalent(ObjcId self, ObjcSel) {
    auto* mi = reinterpret_cast<const NSMenuItemObj*>(self);
    return nsstring_from_utf8(mi->key_equiv ? *mi->key_equiv : "");
}
void nsmenuitem_setEnabled(ObjcId self, ObjcSel, signed char en) {
    auto* mi = reinterpret_cast<NSMenuItemObj*>(self);
    mi->enabled = (en != 0);
    menu_item_changed(mi);
}
signed char nsmenuitem_isEnabled(ObjcId self, ObjcSel) {
    return menu_enabled(*reinterpret_cast<const NSMenuItemObj*>(self));
}

ObjcId nsmenu_initWithTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* m = reinterpret_cast<NSMenuObj*>(self);
    if (!m->title) m->title = new std::string();
    *m->title = nsstring_to_utf8(title);
    if (!m->items) m->items = new std::vector<ObjcId>();
    return self;
}
ObjcId nsmenu_init(ObjcId self, ObjcSel) {
    return nsmenu_initWithTitle(self, nullptr, nullptr);
}
void nsmenu_setDelegate(ObjcId self, ObjcSel, ObjcId delegate) {
    auto* m = reinterpret_cast<NSMenuObj*>(self);
    if (m->delegate != delegate) {
        finn_objc_retain(delegate);
        finn_objc_release(m->delegate);
        m->delegate = delegate;
    }
}
ObjcId nsmenu_delegate(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSMenuObj*>(self)->delegate;
}

// --- NSBezierPath ---
ObjcClass* g_cls_nsbezierpath = nullptr;
void nsbezierpath_dtor(ObjcId self) {
    delete reinterpret_cast<NSBezierPathObj*>(self)->geometry;
}
ObjcId nsbezierpath_init(ObjcId self, ObjcSel) {
    if (!self) return nullptr;
    auto* path = reinterpret_cast<NSBezierPathObj*>(self);
    if (!path->geometry) path->geometry = new drawing::Path();
    path->line_width = 1;
    return self;
}
drawing::Path& geometry(ObjcId self) {
    auto* path = reinterpret_cast<NSBezierPathObj*>(self);
    if (!path->geometry) nsbezierpath_init(self, nullptr);
    return *path->geometry;
}
ObjcId nsbezierpath_empty(ObjcId, ObjcSel) {
    auto obj = finn_objc_alloc_object(g_cls_nsbezierpath, sizeof(NSBezierPathObj));
    return finn_objc_autorelease(nsbezierpath_init(obj, nullptr));
}
void nsbezierpath_appendRoundedRect(ObjcId self, ObjcSel, DarwinRect rect, double x, double y) {
    geometry(self).shape(drawing::Path::Rounded, rect, x, y);
}
ObjcId nsbezierpath_roundedRect(ObjcId cls, ObjcSel sel, DarwinRect rect, double x, double y) {
    auto obj = nsbezierpath_empty(cls, sel);
    if (obj) nsbezierpath_appendRoundedRect(obj, sel, rect, x, y);
    return obj;
}
ObjcId nsbezierpath_with_rect(ObjcId cls, ObjcSel sel, DarwinRect rect) {
    auto obj = nsbezierpath_empty(cls, sel);
    if (obj) geometry(obj).shape(drawing::Path::Rectangle, rect);
    return obj;
}
ObjcId nsbezierpath_oval(ObjcId cls, ObjcSel sel, DarwinRect rect) {
    auto obj = nsbezierpath_empty(cls, sel);
    if (obj) geometry(obj).shape(drawing::Path::Oval, rect);
    return obj;
}
DarwinRect nsbezierpath_bounds(ObjcId self, ObjcSel) { return geometry(self).bounds(); }
DarwinPoint nsbezierpath_current(ObjcId self, ObjcSel) { return geometry(self).current(); }
void nsbezierpath_move(ObjcId self, ObjcSel, DarwinPoint p) { geometry(self).move(p); }
void nsbezierpath_line(ObjcId self, ObjcSel, DarwinPoint p) { geometry(self).line(p); }
void nsbezierpath_arc(ObjcId self, ObjcSel, DarwinPoint a, DarwinPoint b, double r) {
    geometry(self).corner(a, b, r);
}
void nsbezierpath_close(ObjcId self, ObjcSel) { geometry(self).close(); }
void* nsbezierpath_cgpath(ObjcId self, ObjcSel) {
    const DarwinRect r = nsbezierpath_bounds(self, nullptr);
    return finn_cgpath_create_with_rect(r.origin.x, r.origin.y, r.size.width,
                                        r.size.height);
}

// CATransaction brackets layer animations.  This runtime has no layer
// animation engine, so begin/commit only track nesting (and the
// disable-actions/duration values guests read back).
namespace {
thread_local int g_catransaction_depth = 0;
thread_local bool g_catransaction_disabled = false;
thread_local double g_catransaction_duration = 0.0;
}  // namespace

void catransaction_begin(ObjcId, ObjcSel) { ++g_catransaction_depth; }
void catransaction_commit(ObjcId, ObjcSel) {
    if (g_catransaction_depth > 0) --g_catransaction_depth;
}
void catransaction_set_disable_actions(ObjcId, ObjcSel, signed char flag) {
    g_catransaction_disabled = flag != 0;
}
signed char catransaction_disable_actions(ObjcId, ObjcSel) {
    return g_catransaction_disabled ? 1 : 0;
}
void catransaction_set_animation_duration(ObjcId, ObjcSel, double duration) {
    g_catransaction_duration = duration;
}
double catransaction_animation_duration(ObjcId, ObjcSel) {
    return g_catransaction_duration;
}

void nsbezierpath_setLineWidth(ObjcId self, ObjcSel, double value) {
    if (std::isfinite(value) && value >= 0)
        reinterpret_cast<NSBezierPathObj*>(self)->line_width = value;
}
double nsbezierpath_lineWidth(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSBezierPathObj*>(self)->line_width;
}

void draw_bezier(ObjcId self, bool stroke) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    using Path = drawing::Path;
    QPainterPath curve;
    curve.setFillRule(Qt::WindingFill);
    for (const auto& part : geometry(self).elements()) {
        const auto& [origin, size] = part.box;
        const QRectF r(origin.x, origin.y, size.width, size.height);
        switch (part.kind) {
        case Path::Move: curve.moveTo(r.topLeft()); break;
        case Path::Line: curve.lineTo(r.topLeft()); break;
        case Path::Close: curve.closeSubpath(); break;
        case Path::Rectangle: curve.addRect(r); break;
        case Path::Oval: curve.addEllipse(r); break;
        case Path::Rounded: curve.addRoundedRect(r, part.a, part.b, Qt::AbsoluteSize); break;
        case Path::Arc: {
            // Qt uses positive angles toward negative Y in logical coordinates.
            constexpr double degrees = -180 / std::numbers::pi;
            curve.arcTo(r, part.a * degrees, part.b * degrees);
            break;
        }
        }
    }
    auto& p = *current_painter;
    if (stroke) {
        QPen pen = p.pen();
        pen.setWidthF(nsbezierpath_lineWidth(self, nullptr));
        p.strokePath(curve, pen);
    } else p.fillPath(curve, p.brush());
#else
    (void)self; (void)stroke;
#endif
}
void nsbezierpath_fill(ObjcId self, ObjcSel) { draw_bezier(self, false); }
void nsbezierpath_stroke(ObjcId self, ObjcSel) { draw_bezier(self, true); }

// --- NSScreen (geometry from the host display; zero frame headless) ---
struct NSScreenObj {
    ObjcObject base;
    DarwinRect frame;
    DarwinRect visible_frame;
    double backing_scale;
};

ObjcClass* g_cls_nsscreen = nullptr;

#ifdef FINN_DARWIN_QT6
static DarwinRect screen_rect_from_qrect(const QRect& r) {
    return DarwinRect{{static_cast<double>(r.x()), static_cast<double>(r.y())},
                      {static_cast<double>(r.width()), static_cast<double>(r.height())}};
}
#endif

static ObjcId make_nsscreen(const DarwinRect& frame, const DarwinRect& visible, double scale) {
    if (!g_cls_nsscreen) return nullptr;
    auto* s = reinterpret_cast<NSScreenObj*>(
        finn_objc_alloc_object(g_cls_nsscreen, sizeof(NSScreenObj)));
    if (!s) return nullptr;
    s->frame = frame;
    s->visible_frame = visible;
    s->backing_scale = scale > 0.0 ? scale : 1.0;
    return reinterpret_cast<ObjcId>(s);
}

static ObjcId nsscreen_main_screen_obj() {
#ifdef FINN_DARWIN_QT6
    if (QGuiApplication::primaryScreen() != nullptr) {
        QScreen* scr = QGuiApplication::primaryScreen();
        return make_nsscreen(screen_rect_from_qrect(scr->geometry()),
                             screen_rect_from_qrect(scr->availableGeometry()),
                             scr->devicePixelRatio());
    }
#endif
    return make_nsscreen(DarwinRect{{0, 0}, {0, 0}}, DarwinRect{{0, 0}, {0, 0}}, 1.0);
}

static ObjcId nsscreen_mainScreen(ObjcId, ObjcSel) {
    static ObjcId main_screen = nullptr;
    if (!main_screen) main_screen = nsscreen_main_screen_obj();
    return main_screen;
}

static ObjcId nsscreen_screens(ObjcId, ObjcSel) {
    ObjcId screen = nsscreen_mainScreen(nullptr, nullptr);
    ObjcClass* arr_cls = finn_objc_getClass("NSArray");
    if (!arr_cls || !screen) return nullptr;
    ObjcId items[1] = {screen};
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(arr_cls),
                                  "arrayWithObjects:count:", items,
                                  static_cast<std::size_t>(1));
}

static DarwinRect nsscreen_frame(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSScreenObj*>(self)->frame
                : DarwinRect{{0, 0}, {0, 0}};
}
static DarwinRect nsscreen_visibleFrame(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSScreenObj*>(self)->visible_frame
                : DarwinRect{{0, 0}, {0, 0}};
}
static double nsscreen_backingScaleFactor(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSScreenObj*>(self)->backing_scale : 1.0;
}

// --- NSParagraphStyle storage (values are recorded and returned) ---
struct NSParagraphStyleObj {
    ObjcObject base;
    std::int64_t alignment;
    double line_spacing;
    double paragraph_spacing;
    double head_indent;
    double first_line_head_indent;
    double tail_indent;
    double minimum_line_height;
    double maximum_line_height;
};

static void nsparastyle_setAlignment(ObjcId self, ObjcSel, std::int64_t v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->alignment = v;
}
static std::int64_t nsparastyle_alignment(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->alignment : 0;
}
static void nsparastyle_setLineSpacing(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->line_spacing = v;
}
static double nsparastyle_lineSpacing(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->line_spacing : 0.0;
}
static void nsparastyle_setParagraphSpacing(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->paragraph_spacing = v;
}
static double nsparastyle_paragraphSpacing(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->paragraph_spacing : 0.0;
}
static void nsparastyle_setHeadIndent(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->head_indent = v;
}
static double nsparastyle_headIndent(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->head_indent : 0.0;
}
static void nsparastyle_setFirstLineHeadIndent(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->first_line_head_indent = v;
}
static double nsparastyle_firstLineHeadIndent(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->first_line_head_indent : 0.0;
}
static void nsparastyle_setTailIndent(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->tail_indent = v;
}
static double nsparastyle_tailIndent(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->tail_indent : 0.0;
}
static void nsparastyle_setMinimumLineHeight(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->minimum_line_height = v;
}
static double nsparastyle_minimumLineHeight(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->minimum_line_height : 0.0;
}
static void nsparastyle_setMaximumLineHeight(ObjcId self, ObjcSel, double v) {
    if (self) reinterpret_cast<NSParagraphStyleObj*>(self)->maximum_line_height = v;
}
static double nsparastyle_maximumLineHeight(ObjcId self, ObjcSel) {
    return self ? reinterpret_cast<const NSParagraphStyleObj*>(self)->maximum_line_height : 0.0;
}
signed char nsimage_setName(ObjcId self, ObjcSel, ObjcId name) {
    auto* img = reinterpret_cast<NSImageObj*>(self);
    const auto key = nsstring_to_utf8(name);
    std::lock_guard lock(named_image_lock);
    auto other = named_images.find(key);
    if (other != named_images.end() && other->second != self) return 0;
    forget_image_name(self);
    delete img->name;
    img->name = key.empty() ? nullptr : new std::string(key);
    if (img->name) named_images[key] = self;
    return 1;
}
ObjcId nsimage_name(ObjcId self, ObjcSel) {
    auto* img = reinterpret_cast<NSImageObj*>(self);
    std::lock_guard lock(named_image_lock);
    return img->name ? nsstring_from_utf8(*img->name) : nullptr;
}
void nsimage_setTemplate(ObjcId self, ObjcSel, signed char is_template) {
    auto* img = reinterpret_cast<NSImageObj*>(self);
    img->is_template = is_template != 0;
    delete img->status_source;
    img->status_source = nullptr;
}
signed char nsimage_isTemplate(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSImageObj*>(self)->is_template ? 1 : 0;
}
ObjcId nscolor_rgba(ObjcId, ObjcSel, double, double, double, double);

ObjcId dynamic_color(ObjcId value, NSColorObj::Source source) {
    reinterpret_cast<NSColorObj*>(value)->source = source;
    return value;
}
ObjcId nscolor_controlAccentColor(ObjcId self, ObjcSel sel) {
#ifdef FINN_DARWIN_QT6
    const QColor accent = finn::ui::FinnThemeManager::instance().tokens().accent;
    return dynamic_color(nscolor_rgba(self, sel, accent.redF(), accent.greenF(), accent.blueF(),
                                     accent.alphaF()), NSColorObj::Source::Accent);
#else
    return nscolor_rgba(self, sel, 0.0, 102.0 / 255.0, 219.0 / 255.0, 1.0);
#endif
}
void nscolor_set(ObjcId self, ObjcSel sel) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    auto* c = reinterpret_cast<NSColorObj*>(self);
    auto color = resolved_color(*c);
    const std::string_view method(finn_sel_getName(sel));
    if (method != "setStroke") current_painter->setBrush(color);
    if (method != "setFill") current_painter->setPen(color);
#else
    (void)self; (void)sel;
#endif
}
ObjcId nscolor_windowBackground(ObjcId self, ObjcSel sel) {
#ifdef FINN_DARWIN_QT6
    const QColor color = finn::ui::FinnThemeManager::instance().tokens().bone;
    return dynamic_color(nscolor_rgba(self, sel, color.redF(), color.greenF(), color.blueF(),
                                     color.alphaF()), NSColorObj::Source::Window);
#else
    (void)self; (void)sel;
    return nullptr;
#endif
}
ObjcId nscolor_secondarySystemFill(ObjcId self, ObjcSel sel) {
#ifdef FINN_DARWIN_QT6
    const auto color = finn::ui::FinnThemeManager::instance().tokens().hair;
    auto value = nscolor_rgba(self, sel, color.redF(), color.greenF(), color.blueF(), color.alphaF());
    return finn_objc_autorelease(dynamic_color(value, NSColorObj::Source::SubtleFill));
#else
    (void)self; (void)sel;
    return nullptr;
#endif
}
ObjcId nsgraphicscontext_currentContext(ObjcId, ObjcSel) {
#ifdef FINN_DARWIN_QT6
    if (current_painter) {
        static thread_local ObjcId context = finn_objc_alloc_object(finn_objc_getClass("NSGraphicsContext"));
        return context;
    }
#endif
    return nullptr;
}
void nsgraphicscontext_state(ObjcId, ObjcSel sel) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    if (std::string_view(sel) == "saveGraphicsState") {
        current_painter->save();
        ++graphics_depth;
    } else if (graphics_depth) {
        current_painter->restore();
        --graphics_depth;
    }
#else
    (void)sel;
#endif
}
void nsgraphicscontext_composite(ObjcId, ObjcSel, std::uintptr_t op) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    static constexpr QPainter::CompositionMode modes[] = {
        QPainter::CompositionMode_Clear, QPainter::CompositionMode_Source,
        QPainter::CompositionMode_SourceOver, QPainter::CompositionMode_SourceIn,
        QPainter::CompositionMode_SourceOut, QPainter::CompositionMode_SourceAtop,
        QPainter::CompositionMode_DestinationOver, QPainter::CompositionMode_DestinationIn,
        QPainter::CompositionMode_DestinationOut, QPainter::CompositionMode_DestinationAtop,
        QPainter::CompositionMode_Xor
    };
    if (op < std::size(modes)) current_painter->setCompositionMode(modes[op]);
    else std::fprintf(stderr, "finn-darwin: unsupported compositing operation %zu\n", std::size_t(op));
#else
    (void)op;
#endif
}

void nsmenu_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* m = reinterpret_cast<NSMenuObj*>(self);
    if (!m->title) m->title = new std::string();
    *m->title = nsstring_to_utf8(title);
#ifdef FINN_DARWIN_QT6
    if (m->menu) m->menu->setTitle(QString::fromStdString(*m->title));
#endif
    macos_menu_publish();
}
ObjcId nsmenu_title(ObjcId self, ObjcSel) {
    auto* m = reinterpret_cast<const NSMenuObj*>(self);
    return nsstring_from_utf8(m->title ? *m->title : "");
}
std::intptr_t nsmenu_numberOfItems(ObjcId self, ObjcSel) {
    auto* m = reinterpret_cast<const NSMenuObj*>(self);
    return (m && m->items) ? static_cast<std::intptr_t>(m->items->size()) : 0;
}

void nsmenu_insertItem(ObjcId self, ObjcSel, ObjcId item, std::intptr_t index) {
    if (!self || !item || index < 0 || index > nsmenu_numberOfItems(self, nullptr)) return;
    auto* m = reinterpret_cast<NSMenuObj*>(self);
    if (!m->items) m->items = new std::vector<ObjcId>();
    m->items->insert(m->items->begin() + index, finn_objc_retain(item));
#ifdef FINN_DARWIN_QT6
    if (m->menu) {
        auto* before = index + 1 < nsmenu_numberOfItems(self, nullptr)
                           ? m->menu->actions().value(index) : nullptr;
        insert_qt_menu_item(m->menu, item, before);
    }
#endif
    macos_menu_publish();
    macos_menu_publish_status();
}

void nsmenu_addItem(ObjcId self, ObjcSel, ObjcId item) {
    nsmenu_insertItem(self, nullptr, item, nsmenu_numberOfItems(self, nullptr));
}

ObjcId nsmenu_insertWithTitle(ObjcId self, ObjcSel, ObjcId title, ObjcSel action,
                              ObjcId key_eq, std::intptr_t index) {
    if (!self || index < 0 || index > nsmenu_numberOfItems(self, nullptr)) return nullptr;
    ObjcId item = finn_objc_alloc_object(g_cls_nsmenuitem, sizeof(NSMenuItemObj));
    nsmenuitem_initWithTitle(item, nullptr, title, action, key_eq);
    reinterpret_cast<NSMenuItemObj*>(item)->validate_action = true;
    nsmenu_insertItem(self, nullptr, item, index);
    finn_objc_release(item);
    return item;
}

ObjcId nsmenu_addItemWithTitleActionKey(ObjcId self, ObjcSel, ObjcId title, ObjcSel action,
                                       ObjcId key_eq) {
    return nsmenu_insertWithTitle(self, nullptr, title, action, key_eq,
                                  nsmenu_numberOfItems(self, nullptr));
}
ObjcId nsmenu_itemAtIndex(ObjcId self, ObjcSel, std::intptr_t idx) {
    auto* m = reinterpret_cast<const NSMenuObj*>(self);
    if (!m || !m->items || idx < 0 || static_cast<std::size_t>(idx) >= m->items->size()) {
        return nullptr;
    }
    return (*m->items)[static_cast<std::size_t>(idx)];
}
ObjcId nsmenu_itemArray(ObjcId self, ObjcSel) {
    auto* m = reinterpret_cast<const NSMenuObj*>(self);
    ObjcClass* arr_cls = finn_objc_getClass("NSMutableArray");
    ObjcId arr = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(arr_cls), "array");
    if (m && m->items) {
        for (ObjcId item : *m->items) {
            objc_send_name<void>(arr, "addObject:", item);
        }
    }
    return finn_objc_autorelease(arr);
}

// AppKit shows the menu synchronously and returns the chosen item's
// result; here the menu is published to finn-shell's top bar (async) and
// this returns immediately that a popup was presented.
signed char nsmenu_popUpMenuPositioningItemAtLocationInView(ObjcId self, ObjcSel,
                                                            ObjcId, DarwinPoint loc,
                                                            ObjcId view) {
    return macos_menu_publish_popup(self, view, loc);
}

void nsmenu_popUpContextMenuWithEventForView(ObjcId, ObjcSel, ObjcId menu,
                                             ObjcId event, ObjcId view) {
    DarwinPoint loc{};
    if (event && finn_objc_respondsToSelector(event, finn_sel_registerName("locationInWindow"))) {
        loc = convert_point(objc_send_name<DarwinPoint>(event, "locationInWindow"), nullptr, view);
    }
    macos_menu_publish_popup(menu, view, loc);
}

// --- NSWindow ---
ObjcId nswindow_init(ObjcId self, ObjcSel, DarwinRect rect, std::uintptr_t,
                     std::uintptr_t, signed char) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    w->frame = rect;
    w->requested_size = rect.size;
    w->min_size = {0.0, 0.0};
    w->title = new std::string();
    w->visible = false;
    w->close_notified = false;
    ObjcId content = finn_objc_alloc_object(g_cls_nsview, sizeof(NSViewObj));
    nsview_initWithFrame(content, nullptr, {{0, 0}, rect.size});
    w->content_view = content;
    if (g_shared_app) {
        auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
        if (app->windows) app->windows->push_back(self);
    }
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    w->window = new QMainWindow();
    w->window->setObjectName(QStringLiteral("finn_guest_root"));
    w->window->setWindowFlags(Qt::Window | Qt::FramelessWindowHint);
    w->window->setStyleSheet(finn::compat::finn_guest_window_qss() + QStringLiteral("\n") +
                             finn::compat::finn_guest_chrome_qss());
    // Reserve the chrome's height so the guest content is not clipped.
    w->window->resize(std::max(120, static_cast<int>(rect.size.width)),
                      std::max(80, static_cast<int>(rect.size.height)) + 40);
    w->window->installEventFilter(new WindowCloseFilter(w, w->window));
    // FinnOS clips the Wayland surface to its own corner radius. A
    // different QWidget mask leaves stale pixels after a palette change.
    if (!QApplication::platformName().startsWith(QStringLiteral("wayland")))
        w->window->installEventFilter(new RoundedGuestFilter(w->window));
    auto* cv = reinterpret_cast<NSViewObj*>(content);
    auto* chrome = new FinnGuestChrome(w->window);
    if (QMenuBar* native = w->window->menuBar()) native->hide();
    attach_main_menu_to_window(w->window);
    // A guest binary often never calls setTitle:. Label the chrome with the
    // bundle's own CFBundleName so the window is identifiable either way.
    if (w->window->windowTitle().isEmpty()) {
        const std::string bundle = main_bundle_path();
        if (!bundle.empty()) {
            std::string err;
            const auto info = parse_plist_file(bundle + "/Contents/Info.plist", &err);
            if (info) {
                const std::string name = info->get_string("CFBundleDisplayName",
                                                          info->get_string("CFBundleName"));
                if (!name.empty()) chrome->set_title(QString::fromStdString(name));
            }
        }
    }
    // Chrome above content in one stack, set as the central widget: Qt lays it
    // out reliably, unlike setMenuWidget() with a frameless QMainWindow.
    auto* wrapper = new QWidget(w->window);
    wrapper->setObjectName(QStringLiteral("finn_guest_wrapper"));
    auto* stack = new QVBoxLayout(wrapper);
    stack->setObjectName(QStringLiteral("finn_guest_stack"));
    stack->setContentsMargins(0, 0, 0, 0);
    stack->setSpacing(0);
    stack->addWidget(chrome);
    if (cv->widget) stack->addWidget(cv->widget, 1);
    w->window->setCentralWidget(wrapper);
#endif
    return self;
}

void nswindow_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    const std::string s = nsstring_to_utf8(title);
    if (!w->title) w->title = new std::string();
    *w->title = s;
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        w->window->setWindowTitle(QString::fromStdString(s));
        if (auto* label =
                w->window->findChild<QLabel*>(QStringLiteral("finn_guest_title"))) {
            label->setText(QString::fromStdString(s));
        }
    }
#endif
}
ObjcId nswindow_title(ObjcId self, ObjcSel) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    return nsstring_from_utf8(w->title ? *w->title : "");
}
ObjcId nswindow_contentView(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->content_view;
}
ObjcId nswindow_contentViewController(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->content_controller;
}
ObjcId nswindow_windowController(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->window_controller;
}
void nswindow_setContentView(ObjcId self, ObjcSel, ObjcId view) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    if (w->content_view != view) {
        finn_objc_retain(view);
        finn_objc_release(w->content_view);
        w->content_view = view;
    }
#ifdef FINN_DARWIN_QT6
    auto* v = reinterpret_cast<NSViewObj*>(view);
    if (w->window) {
        if (auto* stack = w->window->findChild<QVBoxLayout*>(
                QStringLiteral("finn_guest_stack"))) {
            while (stack->count() > (w->toolbar_widget ? 2 : 1)) {
                QLayoutItem* old = stack->takeAt(stack->count() - 1);
                if (old->widget()) old->widget()->setParent(nullptr);
                delete old;
            }
            if (v && v->widget) stack->addWidget(v->widget, 1);
        } else if (v && v->widget) {
            w->window->setCentralWidget(v->widget);
        }
    }
#endif
}
void nswindow_setContentViewController(ObjcId self, ObjcSel, ObjcId controller) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    if (controller == w->content_controller) return;
    auto* previous = w->content_controller;
    w->content_controller = finn_objc_retain(controller);
    // Guest windows can wrap the controller's view in their own frame.
    auto* view = controller ? objc_send_name<ObjcId>(controller, "view") : nullptr;
    if (w->content_controller == controller) {
        if (view && !w->frame.size.width && !w->frame.size.height)
            w->requested_size = w->frame.size = nsview_frame(view, nullptr).size;
        objc_send_name<void>(self, "setContentView:", view);
    }
    finn_objc_release(previous);
}
void nswindow_setMinSize(ObjcId self, ObjcSel, DarwinSize sz) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    w->min_size = sz;
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        w->window->setMinimumSize(std::max(0, static_cast<int>(std::lround(sz.width))),
                                  std::max(0, static_cast<int>(std::lround(sz.height))));
    }
#endif
}
DarwinSize nswindow_minSize(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSWindowObj*>(self)->min_size;
}
void nswindow_setDelegate(ObjcId self, ObjcSel, ObjcId del) {
    compat_weak_store(&reinterpret_cast<NSWindowObj*>(self)->delegate, del);
}
ObjcId nswindow_delegate(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSWindowObj*>(self)->delegate;
}
void nswindow_layoutIfNeeded(ObjcId self, ObjcSel);
void nswindow_makeKeyAndOrderFront(ObjcId self, ObjcSel, ObjcId) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    const bool appearing = !w->visible;
    w->visible = true;
    w->close_notified = false;
    if (appearing) view_lifecycle(w->content_view, "viewWillAppear");
    nswindow_layoutIfNeeded(self, nullptr);
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        attach_main_menu_to_window(w->window);
        w->window->show();
        w->window->raise();
        w->window->activateWindow();
    }
#endif
    if (appearing) view_lifecycle(w->content_view, "viewDidAppear");
}
void nswindow_orderOut(ObjcId self, ObjcSel, ObjcId) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    w->visible = false;
#ifdef FINN_DARWIN_QT6
    if (w->window) w->window->hide();
#endif
}
signed char nswindow_isVisible(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSWindowObj*>(self)->visible ? 1 : 0;
}
DarwinRect nswindow_frame(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSWindowObj*>(self)->frame;
}
ObjcId nswindow_screen(ObjcId, ObjcSel) {
    ObjcClass* screen_cls = finn_objc_getClass("NSScreen");
    if (!screen_cls) return nullptr;
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(screen_cls), "mainScreen");
}
std::uint64_t nswindow_occlusionState(ObjcId self, ObjcSel) {
    // NSWindowOcclusionStateVisible (1<<1) when ordered front.
    return reinterpret_cast<const NSWindowObj*>(self)->visible ? 2u : 0u;
}
void nswindow_setFrameTopLeftPoint(ObjcId self, ObjcSel, DarwinPoint point) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    double screen_height = 0.0;
    if (ObjcId screen = nswindow_screen(nullptr, nullptr)) {
        screen_height = objc_send_name<DarwinRect>(screen, "frame").size.height;
    }
    w->frame.origin.x = point.x;
    w->frame.origin.y = screen_height - point.y - w->frame.size.height;
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        const int h = w->window->height();
        w->window->move(static_cast<int>(std::lround(point.x)),
                        static_cast<int>(std::lround(point.y)));
        (void)h;
    }
#endif
}
DarwinRect nswindow_convertRectFromScreen(ObjcId self, ObjcSel, DarwinRect rect) {
    const auto* w = reinterpret_cast<const NSWindowObj*>(self);
    return DarwinRect{{rect.origin.x - w->frame.origin.x,
                       rect.origin.y - w->frame.origin.y},
                      rect.size};
}
DarwinRect nswindow_convertRectToScreen(ObjcId self, ObjcSel, DarwinRect rect) {
    const auto* w = reinterpret_cast<const NSWindowObj*>(self);
    return DarwinRect{{rect.origin.x + w->frame.origin.x,
                       rect.origin.y + w->frame.origin.y},
                      rect.size};
}
void nswindow_invalidateShadow(ObjcId, ObjcSel) {
    // Shadows are not rendered per-frame here; nothing to recompute.
}
signed char nswindow_makeFirstResponder(ObjcId self, ObjcSel, ObjcId responder) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    if (w->first_responder != responder) {
        finn_objc_release(w->first_responder);
        w->first_responder = finn_objc_retain(responder);
    }
    return 1;
}
ObjcId nswindow_firstResponder(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSWindowObj*>(self)->first_responder;
}
void nswindow_center(ObjcId, ObjcSel) {}
void nswindow_close(ObjcId self, ObjcSel) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        // The event filter handles both this path and a title-bar close.
        w->window->close();
        return;
    }
#endif
    notify_window_close(w);
}

#ifdef FINN_DARWIN_QT6
bool connect_outlet(ObjcId owner, const std::string& name, ObjcId value) {
    if (!owner || !value || name.empty() || name.find(':') != std::string::npos) return false;
    auto* owner_class = finn_object_getClass(owner);
    if (!owner_class || (!owner_class->mach_class_ptr && name != "delegate")) return false;
    std::string setter = "set" + name + ":";
    setter[3] = static_cast<char>(std::toupper(static_cast<unsigned char>(setter[3])));
    ObjcSel sel = finn_sel_registerName(setter.c_str());
    if (finn_objc_respondsToSelector(owner, sel)) {
        objc_send<void>(owner, sel, value);
        return true;
    }
    for (auto* cls = owner_class; cls && cls->mach_class_ptr; cls = cls->superclass) {
        auto it = cls->object_ivars.find(name);
        if (it == cls->object_ivars.end()) it = cls->object_ivars.find("_" + name);
        if (it == cls->object_ivars.end()) continue;
        // The window owns its views for the duration of the main event loop.
        auto* slot = reinterpret_cast<ObjcId*>(reinterpret_cast<char*>(owner) + it->second);
        if (*slot) return false;
        *slot = value;
        return true;
    }
    return false;
}

// IB stores the design size even when a storyboard instantiates the scene
// into a much larger window. Derive every resize from that baseline to
// avoid accumulating rounding error after a sequence of resizes.
class NibResize final : public QObject {
public:
    NibResize(QWidget* parent, QWidget* child, const MainNib::Node& node, const MainNib::Frame& design)
        : QObject(child), child_(child), mask_(node.resize_mask) {
        const auto& f = node.frame;
        left_ = qRound(f.x);
        top_ = qRound(design.height - f.y - f.height);
        right_ = qRound(design.width - f.x - f.width);
        bottom_ = qRound(f.y);
        width_ = qRound(f.width);
        height_ = qRound(f.height);
        if (node.kind == MainNib::Kind::Tabs) {
            // Qt draws the tab strip inside its bounds. AppKit extends its
            // bezel beyond the parent, sometimes by the entire strip height.
            left_ = std::max(0, left_);
            right_ = std::max(0, right_);
            top_ = std::max(0, top_);
            bottom_ = std::max(0, bottom_);
        }
        parent->installEventFilter(this);
        place(parent);
    }

private:
    void place(QWidget* parent) {
        const int w = mask_ & 2 ? parent->width() - left_ - right_ : width_;
        const int h = mask_ & 16 ? parent->height() - top_ - bottom_ : height_;
        const int x = (mask_ & 1) && !(mask_ & 2) ? parent->width() - right_ - w : left_;
        const int y = (mask_ & 32) && !(mask_ & 16) ? parent->height() - bottom_ - h : top_;
        child_->setGeometry(x, y, std::max(1, w), std::max(1, h));
    }
    bool eventFilter(QObject* watched, QEvent* event) override {
        if (event->type() == QEvent::Resize && watched == child_->parentWidget())
            place(static_cast<QWidget*>(watched));
        return false;
    }
    QWidget* child_;
    unsigned mask_;
    int left_, top_, right_, bottom_, width_, height_;
};

bool instantiate_nib(ObjcId app, const MainNib& nib, ObjcId owner = nullptr) {
    using Kind = MainNib::Kind;
    using Id = MainNib::Id;
    std::map<Id, ObjcId> objects;
    std::map<Id, const MainNib::Connection*> actions;
    std::map<Id, const MainNib::Node*> nodes;
    auto string = [](const std::string& text) {
        return finn_objc_autorelease(nsstring_from_utf8(text));
    };
    ObjcId main_menu = nullptr;
    QMainWindow* shortcut_host = nullptr;
    for (const auto& f : nib.number_formats) {
        auto* cls = reinterpret_cast<ObjcId>(finn_objc_getClass("NSNumberFormatter"));
        auto* obj = objc_send_name<ObjcId>(cls, "new");
        if (!obj) return false;
        objc_send_name<void>(obj, "setMinimumIntegerDigits:", f.minimum_digits);
        objc_send_name<void>(obj, "setMaximumIntegerDigits:", f.maximum_digits);
        objc_send_name<void>(obj, "setFormatWidth:", f.width);
        objc_send_name<void>(obj, "setAllowsFloats:", static_cast<signed char>(f.allows_floats));
        objects[f.id] = finn_objc_autorelease(obj);
    }
    // Containers precede their children, but an outlet may reference any
    // other object. Finish constructing the graph before running guest code
    // through the setters, awakeFromNib and the launch delegate.
    for (const auto& n : nib.nodes) {
        nodes[n.id] = &n;
        ObjcId obj = nullptr;
        ObjcId parent = n.parent ? objects.at(n.parent) : nullptr;
        DarwinRect frame{{n.frame.x, n.frame.y}, {n.frame.width, n.frame.height}};
        switch (n.kind) {
            case Kind::Application: objects[n.id] = app; continue;
            case Kind::Owner:
                if (!owner) return false;
                objects[n.id] = owner;
                continue;
            case Kind::WindowController:
            case Kind::ViewController:
            case Kind::Controller: {
                auto* cls = finn_objc_getClass(n.text.c_str());
                auto* expected = n.kind == Kind::WindowController ? g_cls_nswindowcontroller :
                                 n.kind == Kind::ViewController ? g_cls_nsviewcontroller : nullptr;
                auto* ancestor = cls;
                while (ancestor && ancestor != expected) ancestor = ancestor->superclass;
                if (cls && (expected ? ancestor == expected : cls->mach_class_ptr != nullptr))
                    obj = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "new");
                // A loaded guest initializer may decline an independent
                // top-level object. No outlet, action or view can depend on it.
                if (!obj && cls && cls->mach_class_ptr && nib.independent_controller(n)) {
                    std::fprintf(stderr, "finn-darwin: unconnected nib object %s returned nil\n",
                                 n.text.c_str());
                    continue;
                }
                if (!obj || (expected && !finn_objc_isKindOfClass(obj, expected))) {
                    std::fprintf(stderr, "finn-darwin: cannot instantiate nib class %s\n", n.text.c_str());
                    return false;
                }
                if (n.kind == Kind::WindowController) {
                    objc_send_name<void>(obj, "setWindow:", parent);
                } else if (n.kind == Kind::ViewController) {
                    reinterpret_cast<NSWindowObj*>(parent)->content_controller = finn_objc_retain(obj);
                    objc_send_name<void>(obj, "setView:", nswindow_contentView(parent, nullptr));
                }
                break;
            }
            case Kind::Window:
                obj = nswindow_init(finn_objc_alloc_object(g_cls_nswindow, sizeof(NSWindowObj)),
                                    nullptr, frame, 0, 0, 0);
                nswindow_setTitle(obj, nullptr, string(n.text));
                if (owner) {
                    objc_send_name<void>(owner, "setWindow:", obj);
                }
                if (n.visible && !shortcut_host)
                    shortcut_host = reinterpret_cast<NSWindowObj*>(obj)->window;
                break;
            case Kind::Content:
                objects[n.id] = nswindow_contentView(parent, nullptr);
                continue;
            case Kind::Box:
            case Kind::Tabs:
            case Kind::Split: {
                auto* cls = n.kind == Kind::Box ? finn_objc_getClass("NSBox") : g_cls_nsview;
                obj = finn_objc_alloc_object(cls);
                if (n.separator_box) {
                    objc_send_name<ObjcId>(obj, "initWithFrame:", frame);
                    objc_send_name<void>(obj, "setBoxType:", std::uintptr_t{2});
                    break;
                }
                auto* v = reinterpret_cast<NSViewObj*>(obj);
                init_view_defaults(v, frame);
                if (n.kind == Kind::Box) {
                    configure_box(reinterpret_cast<Box*>(obj));
                    auto* box = new QGroupBox(QString::fromStdString(n.text));
                    // Keep a substituted title font within the archived
                    // bounds without shrinking the group's controls.
                    auto font = box->font();
                    int size = QFontInfo(font).pixelSize();
                    while (size > 10 && QFontMetrics(font).horizontalAdvance(box->title()) > n.frame.width - 2)
                        font.setPixelSize(--size);
                    box->setFont(font);
                    v->widget = box;
                } else if (n.kind == Kind::Tabs) v->widget = new QTabWidget;
                else {
                    auto* split = new QSplitter(n.vertical ? Qt::Horizontal : Qt::Vertical);
                    split->setChildrenCollapsible(false);
                    v->widget = split;
                }
                break;
            }
            case Kind::Page:
            case Kind::View:
                obj = nsview_initWithFrame(finn_objc_alloc_object(g_cls_nsview, sizeof(NSViewObj)),
                                           nullptr, frame);
                break;
            case Kind::Scroll:
                obj = nsscrollview_initWithFrame(finn_objc_alloc_object(g_cls_nsscrollview, sizeof(NSViewObj)),
                                                  nullptr, frame);
                reinterpret_cast<NSViewObj*>(obj)->widget->setStyleSheet(QStringLiteral("QScrollArea { border: none; }"));
                break;
            case Kind::TextView:
                obj = nstextview_initWithFrame(finn_objc_alloc_object(g_cls_nstextview, sizeof(NSViewObj)),
                                               nullptr, frame);
                nstextview_setString(obj, nullptr, string(n.text));
                nstextview_setEditable(obj, nullptr, n.editable);
                break;
            case Kind::ArrayController:
                obj = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSArrayController")), "new");
                if (!obj) return false;
                break;
            case Kind::Popup:
                obj = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSPopUpButton")),
                                             "initWithFrame:", frame);
                if (!obj) return false;
                for (const auto& title : n.titles)
                    objc_send_name<void>(obj, "addItemWithTitle:", string(title));
                objc_send_name<void>(obj, "selectItemAtIndex:", static_cast<std::intptr_t>(n.selection));
                nscontrol_setEnabled(obj, nullptr, n.enabled);
                reinterpret_cast<NSViewObj*>(obj)->widget->setStyleSheet(QStringLiteral(
                    "QComboBox { padding: 0 4px; min-height: 0; }"
                    "QComboBox::drop-down { border: none; width: 18px; }"));
                break;
            case Kind::Button:
                // AppKit's push-button frame includes space for its outer bezel.
                if (frame.size.height >= 28) {
                    frame.origin.y += 2;
                    frame.size.height -= 4;
                    if (frame.size.width >= 60) {
                        frame.origin.x += 3;
                        frame.size.width -= 6;
                    }
                }
                obj = nsbutton_initWithFrame(finn_objc_alloc_object(g_cls_nsbutton, sizeof(NSViewObj)),
                                             nullptr, frame);
                nsbutton_setTitle(obj, nullptr, string(n.text));
                // A nib has already allocated the margins in each fixed frame.
                reinterpret_cast<NSViewObj*>(obj)->widget->setStyleSheet(QStringLiteral(
                    "QPushButton { padding: 0 4px; outline: none; }"
                    "QPushButton:focus { border: 2px solid palette(highlight); "
                    "background: palette(button); color: palette(button-text); }"
                    "QPushButton:pressed { color: palette(highlighted-text); background: palette(highlight); }"));
                break;
            case Kind::Field:
                obj = init_text_field(finn_objc_alloc_object(g_cls_nstextfield, sizeof(NSViewObj)),
                                      frame, n.multiline);
                nstextfield_setEditable(obj, nullptr, n.editable);
                nstextfield_setStringValue(obj, nullptr, string(n.text));
                break;
            case Kind::Label:
                obj = nstextfield_labelWithString(nullptr, nullptr, string(n.text));
                nsview_setFrame(obj, nullptr, frame);
                break;
            case Kind::Menu:
                obj = nsmenu_initWithTitle(finn_objc_alloc_object(g_cls_nsmenu, sizeof(NSMenuObj)),
                                           nullptr, string(n.text));
                if (parent) nsmenuitem_setSubmenu(parent, nullptr, obj);
                else main_menu = obj;
                break;
            case Kind::Item:
                obj = nsmenuitem_initWithTitle(finn_objc_alloc_object(g_cls_nsmenuitem, sizeof(NSMenuItemObj)),
                                               nullptr, string(n.text), nullptr, string(n.key));
                nsmenu_addItem(parent, nullptr, obj);
                break;
            case Kind::Separator:
                obj = nsmenuitem_separatorItem(nullptr, nullptr);
                nsmenu_addItem(parent, nullptr, obj);
                break;
        }
        objects[n.id] = finn_objc_autorelease(obj);
        if (n.kind == Kind::Field || n.kind == Kind::Label) {
            if (n.formatter) set_text_formatter(obj, nullptr, objects.at(n.formatter));
            auto* widget = reinterpret_cast<NSViewObj*>(obj)->widget;
            nstextfield_setAlignment(obj, nullptr, layout::nib_alignment(n.alignment));
            if (auto* label = qobject_cast<QLabel*>(widget)) {
                label->setTextFormat(Qt::PlainText);
                // System fonts can have wider glyphs than the archived
                // label. Keep single-line captions readable after substitution.
                if (n.alignment != 1 && n.alignment != 2 && n.text.find('\n') == std::string::npos) {
                    const auto available = nodes.at(n.parent)->frame.width - n.frame.x;
                    const auto width = std::min<double>(available, label->sizeHint().width() + 2);
                    if (width > n.frame.width) label->setMinimumWidth(qRound(width));
                }
            }
            if (auto* edit = qobject_cast<QLineEdit*>(widget)) {
                edit->setStyleSheet(n.formatter && n.frame.width < 48
                    ? QStringLiteral("QLineEdit { padding: 0 1px; }")
                    : QStringLiteral("QLineEdit { padding: 0 5px; }"));
            }
            nscontrol_setEnabled(obj, nullptr, n.enabled);
        }
        if (finn_objc_isKindOfClass(obj, g_cls_nsview) && n.parent) {
            auto* v = reinterpret_cast<NSViewObj*>(obj);
            auto* container = reinterpret_cast<NSViewObj*>(parent);
            const auto& p = *nodes.at(n.parent);
            if (!n.identifier.empty()) nsview_setIdentifier(obj, nullptr, string(n.identifier));
            v->autoresizing_mask = n.resize_mask;
            v->widget->setToolTip(QString::fromStdString(n.tooltip));
            v->widget->setAccessibleName(QString::fromStdString(n.description));
            if (!n.visible) nsview_setHidden(obj, nullptr, 1);
            if (p.kind == Kind::Scroll) {
                nsscrollview_setDocumentView(parent, nullptr, obj);
                compat_weak_store(&v->superview, parent);
                v->widget->setAccessibleName(container->widget->accessibleName());
            } else {
                nsview_addSubview(parent, nullptr, obj);
                if (n.kind == Kind::Page) {
                    auto* tabs = qobject_cast<QTabWidget*>(container->widget);
                    tabs->addTab(v->widget, QString::fromStdString(n.text));
                    if (n.selected) tabs->setCurrentWidget(v->widget);
                } else if (p.kind == Kind::Split) {
                    auto* split = qobject_cast<QSplitter*>(container->widget);
                    split->addWidget(v->widget);
                    split->setStretchFactor(split->indexOf(v->widget), 1);
                } else if (p.autoresizes_subviews && p.frame.width > 0 && n.resize_mask && n.kind != Kind::Button) {
                    new NibResize(container->widget, v->widget, n, p.frame);
                }
            }
        }
    }
    for (const auto& c : nib.connections) {
        if (!c.outlet) actions[c.source] = &c;
        else if (!connect_outlet(objects[c.source], c.label, objects[c.destination]))
            std::fprintf(stderr, "finn-darwin: unconnected nib outlet %s\n", c.label.c_str());
    }
    // Bind controller content before the dependent menu, independent of
    // the order in which Interface Builder archived the two connections.
    for (const auto* name : {"contentArray", "content"}) {
        for (const auto& b : nib.bindings) {
            if (b.name != name) continue;
            if (!objects[b.control] || !objects[b.source]) return false;
            objc_send_name<ObjcId>(objects[b.control], "bind:toObject:withKeyPath:options:",
                string(b.name), objects[b.source], string(b.path), static_cast<ObjcId>(nullptr));
        }
    }
    for (const auto& n : nib.nodes) {
        if (n.kind != Kind::Item && n.kind != Kind::Button && n.kind != Kind::Field &&
            n.kind != Kind::Popup) continue;
        auto obj = objects.at(n.id);
        ObjcId target = nullptr;
        ObjcSel sel = nullptr;
        if (auto* action = actions[n.id]) {
            sel = finn_sel_registerName(action->label.c_str());
            target = objects[action->destination];
            if (action->destination && !target) sel = nullptr;
            if (n.kind != Kind::Item) {
                if (!action->destination) {
                    target = nsapp_delegate(app, nullptr);
                    if (!target || !finn_objc_respondsToSelector(target, sel)) target = app;
                }
                if (!target || !finn_objc_respondsToSelector(target, sel)) sel = nullptr;
            }
        }
        if (n.kind == Kind::Item) {
            nsmenuitem_setTarget(obj, nullptr, target);
            nsmenuitem_setAction(obj, nullptr, sel);
            ObjcId submenu = nsmenuitem_submenu(obj, nullptr);
            auto* item = reinterpret_cast<NSMenuItemObj*>(obj);
            item->validate_action = true;
            nsmenuitem_setEnabled(obj, nullptr, n.enabled && (!submenu || nsmenu_numberOfItems(submenu, nullptr) > 0));
            if (shortcut_host && macos_menu_global_mode() && menu_target(*item) && !submenu && n.key.size() == 1) {
                const auto key = QString::fromStdString(macos_menu::format_shortcut(n.key));
                auto* shortcut = new QShortcut(QKeySequence(key), shortcut_host);
                shortcut->setContext(Qt::ApplicationShortcut);
                QObject::connect(shortcut, &QShortcut::activated, [obj] { invoke_nsmenu_item(obj); });
            }
        } else {
            nscontrol_setTarget(obj, nullptr, target);
            nscontrol_setAction(obj, nullptr, sel);
            if (n.kind == Kind::Button) nscontrol_setEnabled(obj, nullptr, n.enabled && sel);
        }
    }
    if (main_menu) nsapp_setMainMenu(app, nullptr, main_menu);
    auto awake = finn_sel_registerName("awakeFromNib");
    for (const auto& n : nib.nodes) {
        if ((n.kind == Kind::Owner || n.kind == Kind::Controller || n.kind == Kind::ViewController ||
             n.kind == Kind::WindowController) && finn_objc_respondsToSelector(objects[n.id], awake))
            objc_send<void>(objects[n.id], awake);
    }
    auto notify = [&](Kind kind, const char* name) {
        auto sel = finn_sel_registerName(name);
        for (const auto& n : nib.nodes) {
            if (n.kind != kind || !finn_objc_respondsToSelector(objects[n.id], sel)) continue;
            if (kind == Kind::ViewController && !std::strcmp(name, "viewDidLoad"))
                reinterpret_cast<NSViewControllerObj*>(objects[n.id])->loaded = true;
            objc_send<void>(objects[n.id], sel);
        }
    };
    notify(Kind::ViewController, "viewDidLoad");
    notify(Kind::WindowController, "windowDidLoad");
    for (const auto& n : nib.nodes) {
        if (n.kind == Kind::Window && n.visible)
            nswindow_makeKeyAndOrderFront(objects[n.id], nullptr, nullptr);
    }
    return true;
}
#endif

int shim_NSApplicationMain(int, const char**) {
    MainNib nib;
    std::string error;
    if (!read_main_nib(main_bundle_path(), nib, error)) {
        std::fprintf(stderr, "finn-darwin: cannot load main interface: %s\n", error.c_str());
        return 1;
    }
    ObjcId app = nsapp_shared(nullptr, nullptr);
    if (!nib.nodes.empty()) {
#ifdef FINN_DARWIN_QT6
        if (!instantiate_nib(app, nib)) return 1;
#else
        std::fprintf(stderr, "finn-darwin: main nib requires the Qt6 display backend\n");
        return 1;
#endif
    }
    nsapp_run(app, nullptr);
    return 0;
}

// --- NSWindowController (window-owning controller; holds a real NSWindow) ---
void nswindowcontroller_dtor(ObjcId obj) {
    auto* c = reinterpret_cast<NSWindowControllerObj*>(obj);
    finn_objc_release(c->nib_name);
    finn_objc_release(c->window);
    c->window = nullptr;
}
ObjcId nswindowcontroller_init(ObjcId self, ObjcSel) { return self; }
ObjcId nswindowcontroller_initWithWindowNibName(ObjcId self, ObjcSel, ObjcId name) {
    auto* c = reinterpret_cast<NSWindowControllerObj*>(self);
    c->nib_name = finn_objc_retain(name);
    return self;
}
ObjcId nswindowcontroller_windowNibName(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowControllerObj*>(self)->nib_name;
}
signed char nswindowcontroller_isWindowLoaded(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowControllerObj*>(self)->window != nullptr;
}
ObjcId nswindowcontroller_initWithWindow(ObjcId self, ObjcSel, ObjcId window) {
    auto* c = reinterpret_cast<NSWindowControllerObj*>(self);
    if (c->window != window) {
        auto* old = reinterpret_cast<NSWindowObj*>(c->window);
        if (old && old->window_controller == self) compat_weak_store(&old->window_controller, nullptr);
        c->window = finn_objc_retain(window);
        if (window) compat_weak_store(&reinterpret_cast<NSWindowObj*>(window)->window_controller, self);
        finn_objc_release(reinterpret_cast<ObjcId>(old));
    }
    return self;
}
ObjcId nswindowcontroller_window(ObjcId self, ObjcSel) {
    auto* c = reinterpret_cast<NSWindowControllerObj*>(self);
    if (c->window || c->loading) return c->window;
    c->loading = true;
    if (auto name = objc_send_name<ObjcId>(self, "windowNibName")) {
#ifdef FINN_DARWIN_QT6
        MainNib nib;
        std::string error;
        if (!read_window_nib(main_bundle_path(), nsstring_to_utf8(name), self->isa->name, nib, error)) {
            std::fprintf(stderr, "finn-darwin: cannot load window interface: %s\n", error.c_str());
        } else if (instantiate_nib(nsapp_shared(nullptr, nullptr), nib, self) && c->window) {
            objc_send_name<void>(self, "windowDidLoad");
        } else {
            nswindowcontroller_initWithWindow(self, nullptr, nullptr);
        }
#else
        (void)name;
        std::fprintf(stderr, "finn-darwin: window nib requires the Qt6 display backend\n");
#endif
    }
    c->loading = false;
    return c->window;
}
void nswindowcontroller_windowDidLoad(ObjcId, ObjcSel) {}
void nswindowcontroller_showWindow(ObjcId self, ObjcSel, ObjcId sender) {
    if (auto window = objc_send_name<ObjcId>(self, "window"))
        objc_send_name<void>(window, "makeKeyAndOrderFront:", sender);
}
void nswindowcontroller_setWindow(ObjcId self, ObjcSel, ObjcId window) {
    nswindowcontroller_initWithWindow(self, nullptr, window);
}
ObjcId nswindowcontroller_contentViewController(ObjcId self, ObjcSel) {
    auto* window = objc_send_name<ObjcId>(self, "window");
    return window ? objc_send_name<ObjcId>(window, "contentViewController") : nullptr;
}
void nswindowcontroller_setContentViewController(ObjcId self, ObjcSel, ObjcId controller) {
    if (auto* window = objc_send_name<ObjcId>(self, "window"))
        objc_send_name<void>(window, "setContentViewController:", controller);
}

// --- NSViewController (lazy view loading, as AppKit) ---
void nsviewcontroller_dtor(ObjcId obj) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(obj);
    finn_objc_release(c->view);
    compat_weak_store(&c->parent, nullptr);
    finn_objc_release(c->title);
    finn_objc_release(c->identifier);
    finn_objc_release(c->children);
    finn_objc_release(c->represented_object);
    c->view = nullptr;
    c->represented_object = nullptr;
}
ObjcId nsviewcontroller_init(ObjcId self, ObjcSel) { return self; }
ObjcId nsviewcontroller_viewDidLoad(ObjcId self, ObjcSel) { return self; }
void nsviewcontroller_loadView(ObjcId self, ObjcSel) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    if (c->view) return;
    ObjcClass* view_cls = finn_objc_getClass("NSView");
    if (!view_cls) return;
    ObjcId view = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(view_cls), "alloc");
    view = objc_send_name<ObjcId>(view, "initWithFrame:", DarwinRect{{0, 0}, {0, 0}});
    c->view = view;
    if (view) compat_weak_store(&reinterpret_cast<NSViewObj*>(view)->controller, self);
}
ObjcId nsviewcontroller_view(ObjcId self, ObjcSel) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    if (std::getenv("FINN_DARWIN_VIEW_DEBUG")) {
        std::fprintf(stderr,
                     "finn-darwin[vc-view]: self=%p isa=%s stored_view=%p stored_isa=%s\n",
                     (void*)self, self && self->isa ? self->isa->name.c_str() : "?",
                     (void*)c->view,
                     c->view && c->view->isa ? c->view->isa->name.c_str() : "?");
    }
    if (!c->view) {
        // Guest overrides of loadView run here; the base implementation
        // above supplies a plain NSView when they do not.
        if (finn_objc_respondsToSelector(self, finn_sel_registerName("loadView"))) {
            objc_send_name<void>(self, "loadView");
        }
        if (!c->view) nsviewcontroller_loadView(self, nullptr);
        if (!c->loaded) {
            c->loaded = true;
            if (finn_objc_respondsToSelector(self, finn_sel_registerName("viewDidLoad"))) {
                objc_send_name<void>(self, "viewDidLoad");
            }
        }
    }
    return c->view;
}
void nsviewcontroller_setView(ObjcId self, ObjcSel, ObjcId view) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    if (c->view == view || (view && !finn_objc_isKindOfClass(view, g_cls_nsview))) return;
    if (auto* old = reinterpret_cast<NSViewObj*>(c->view); old && old->controller == self)
        compat_weak_store(&old->controller, nullptr);
    if (view) compat_weak_store(&reinterpret_cast<NSViewObj*>(view)->controller, self);
    finn_objc_retain(view);
    finn_objc_release(c->view);
    c->view = view;
}
ObjcId nsviewcontroller_representedObject(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewControllerObj*>(self)->represented_object;
}
void nsviewcontroller_setRepresentedObject(ObjcId self, ObjcSel, ObjcId object) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    if (c->represented_object == object) return;
    finn_objc_retain(object);
    finn_objc_release(c->represented_object);
    c->represented_object = object;
}

// --- NSWindow appearance/stack setters (stored, Qt-applied where the
// compositor model allows; window level is compositor-owned here) ---
void nswindow_setLevel(ObjcId self, ObjcSel, std::int64_t level) {
    reinterpret_cast<NSWindowObj*>(self)->level = level;
}
std::int64_t nswindow_level(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->level;
}
void nswindow_setCollectionBehavior(ObjcId self, ObjcSel, std::uint64_t behavior) {
    reinterpret_cast<NSWindowObj*>(self)->collection_behavior = behavior;
}
std::uint64_t nswindow_collectionBehavior(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->collection_behavior;
}
void nswindow_setAnimationBehavior(ObjcId self, ObjcSel, std::int64_t behavior) {
    reinterpret_cast<NSWindowObj*>(self)->animation_behavior = behavior;
}
std::int64_t nswindow_animationBehavior(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->animation_behavior;
}
void nswindow_setOpaque(ObjcId self, ObjcSel, signed char opaque) {
    reinterpret_cast<NSWindowObj*>(self)->opaque = opaque != 0;
}
signed char nswindow_isOpaque(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->opaque ? 1 : 0;
}
void nswindow_setMovableByWindowBackground(ObjcId self, ObjcSel, signed char movable) {
    reinterpret_cast<NSWindowObj*>(self)->movable_by_background = movable != 0;
}
signed char nswindow_isMovableByWindowBackground(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->movable_by_background ? 1 : 0;
}
void nswindow_setBackgroundColor(ObjcId self, ObjcSel, ObjcId color) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    if (w->background_color != color) {
        finn_objc_retain(color);
        finn_objc_release(w->background_color);
        w->background_color = color;
    }
#ifdef FINN_DARWIN_QT6
    if (w->window && color) {
        if (auto* nscolor = reinterpret_cast<NSColorObj*>(color)) {
            QPalette palette = w->window->palette();
            palette.setColor(QPalette::Window, resolved_color(*nscolor));
            w->window->setPalette(palette);
        }
    }
#endif
}
ObjcId nswindow_backgroundColor(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->background_color;
}

// --- NSView tracking areas (stored; mouse-tracking delivery is not
// modelled by the bridge, so areas exist but generate no events) ---
void nsview_addTrackingArea(ObjcId self, ObjcSel, ObjcId area) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (!v || !area) return;
    if (!v->tracking_areas) v->tracking_areas = new std::vector<ObjcId>();
    v->tracking_areas->push_back(finn_objc_retain(area));
}
ObjcId nsview_trackingAreas(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    ObjcId arr = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "array");
    if (v && v->tracking_areas) {
        for (ObjcId area : *v->tracking_areas) {
            objc_send_name<void>(arr, "addObject:", area);
        }
    }
    return finn_objc_autorelease(arr);
}

// --- NSLayoutGuide / NSLayoutConstraint -----------------------------------
ObjcClass* g_cls_nslayoutconstraint = nullptr;
ObjcClass* g_cls_nslayoutguide = nullptr;

void nslayoutconstraint_dtor(ObjcId obj) {
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(obj);
    compat_weak_store(&c->first_item, nullptr);
    compat_weak_store(&c->second_item, nullptr);
    compat_weak_store(&c->owner, nullptr);
}
ObjcId nslayoutconstraint_constraintWithItem(ObjcId cls, ObjcSel, ObjcId first_item,
                                             std::int64_t first_attr, std::int64_t relation,
                                             ObjcId second_item, std::int64_t second_attr,
                                             double multiplier, double constant) {
    (void)cls;
    ObjcId obj = finn_objc_alloc_object(g_cls_nslayoutconstraint,
                                        sizeof(NSLayoutConstraintObj));
    if (!obj) return nullptr;
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(obj);
    compat_weak_store(&c->first_item, first_item);
    c->first_attribute = first_attr;
    c->relation = relation;
    compat_weak_store(&c->second_item, second_item);
    c->second_attribute = second_attr;
    c->multiplier = multiplier;
    c->constant = constant;
    c->priority = 1000;
    return finn_objc_autorelease(obj);
}
ObjcId nslayoutconstraint_firstItem(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->first_item;
}
std::int64_t nslayoutconstraint_firstAttribute(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->first_attribute;
}
std::int64_t nslayoutconstraint_relation(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->relation;
}
ObjcId nslayoutconstraint_secondItem(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->second_item;
}
std::int64_t nslayoutconstraint_secondAttribute(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->second_attribute;
}
double nslayoutconstraint_multiplier(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->multiplier;
}
double nslayoutconstraint_constant(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->constant;
}
signed char nslayoutconstraint_isActive(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->owner ? 1 : 0;
}
ObjcId layout_view(ObjcId obj) {
    if (finn_objc_isKindOfClass(obj, g_cls_nslayoutguide))
        return reinterpret_cast<NSLayoutGuideObj*>(obj)->owner;
    return finn_objc_isKindOfClass(obj, g_cls_nsview) ? obj : nullptr;
}

void nsview_addConstraint(ObjcId self, ObjcSel, ObjcId obj) {
    if (!self || !finn_objc_isKindOfClass(obj, g_cls_nslayoutconstraint)) return;
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(obj);
    if (c->owner || !c->first_item) return;
    auto* view = reinterpret_cast<NSViewObj*>(self);
    if (!view->constraints) view->constraints = new std::vector<ObjcId>();
    view->constraints->push_back(finn_objc_retain(obj));
    compat_weak_store(&c->owner, self);
    view->needs_layout = true;
}

void nsview_removeConstraint(ObjcId self, ObjcSel, ObjcId obj) {
    if (!self || !finn_objc_isKindOfClass(obj, g_cls_nslayoutconstraint)) return;
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(obj);
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (c->owner != self || !v->constraints) return;
    if (!std::erase(*v->constraints, obj)) return;
    compat_weak_store(&c->owner, nullptr);
    v->needs_layout = true;
    finn_objc_release(obj);
}

void nslayoutconstraint_setActive(ObjcId self, ObjcSel, signed char active) {
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(self);
    if (!active) {
        nsview_removeConstraint(c->owner, nullptr, self);
        return;
    }
    if (c->owner) return;
    ObjcId first = layout_view(c->first_item);
    ObjcId second = layout_view(c->second_item);
    if (!first || (c->second_attribute && !second)) return;
    if (second) {
        // A sibling constraint belongs to the nearest common ancestor.
        std::unordered_set<ObjcId> ancestors;
        while (second && ancestors.insert(second).second)
            second = reinterpret_cast<NSViewObj*>(second)->superview;
        while (first && !ancestors.contains(first))
            first = reinterpret_cast<NSViewObj*>(first)->superview;
    }
    if (first) nsview_addConstraint(first, nullptr, self);
}

void invalidate_view_layout(ObjcId owner) {
    if (!owner) return;
    reinterpret_cast<NSViewObj*>(owner)->needs_layout = true;
#ifdef FINN_DARWIN_QT6
    auto window = nsview_window(owner, nullptr);
    auto* w = reinterpret_cast<NSWindowObj*>(window);
    if (!w || !w->visible || !w->window || w->layout_queued) return;
    // Constraint updates in an animation block belong to a single pass.
    // Waiting until the next event also avoids entering guest code midway
    // through a setter or solving a temporarily inconsistent set of rules.
    w->layout_queued = true;
    std::shared_ptr<ObjcObject> hold(finn_objc_retain(window), finn_objc_release);
    QTimer::singleShot(0, w->window, [hold, w] {
        if (w->visible) nswindow_layoutIfNeeded(hold.get(), nullptr);
        w->layout_queued = false;
    });
#endif
}

void nslayoutconstraint_setConstant(ObjcId self, ObjcSel, double constant) {
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(self);
    if (constant == c->constant || !std::isfinite(constant)) return;
    c->constant = constant;
    invalidate_view_layout(c->owner);
}
float nslayoutconstraint_priority(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutConstraintObj*>(self)->priority;
}
void nslayoutconstraint_setPriority(ObjcId self, ObjcSel, float priority) {
    auto* c = reinterpret_cast<NSLayoutConstraintObj*>(self);
    if (priority > 0 && priority <= 1000) c->priority = priority;
}
void nslayoutconstraint_activateConstraints(ObjcId, ObjcSel, ObjcId constraints) {
    if (!constraints) return;
    std::int64_t count = 0;
    if (finn_objc_respondsToSelector(constraints, finn_sel_registerName("count"))) {
        count = objc_send_name<std::int64_t>(constraints, "count");
    }
    for (std::int64_t i = 0; i < count; ++i) {
        ObjcId item = objc_send_name<ObjcId>(constraints, "objectAtIndex:", i);
        if (item && finn_objc_respondsToSelector(item, finn_sel_registerName("setActive:"))) {
            objc_send_name<void>(item, "setActive:", static_cast<signed char>(1));
        }
    }
}
void nslayoutconstraint_deactivateConstraints(ObjcId, ObjcSel, ObjcId constraints) {
    if (!constraints) return;
    std::int64_t count = 0;
    if (finn_objc_respondsToSelector(constraints, finn_sel_registerName("count"))) {
        count = objc_send_name<std::int64_t>(constraints, "count");
    }
    for (std::int64_t i = 0; i < count; ++i) {
        ObjcId item = objc_send_name<ObjcId>(constraints, "objectAtIndex:", i);
        if (item && finn_objc_respondsToSelector(item, finn_sel_registerName("setActive:"))) {
            objc_send_name<void>(item, "setActive:", static_cast<signed char>(0));
        }
    }
}

ObjcId nslayoutconstraint_constraintsWithVisualFormat(ObjcId, ObjcSel, ObjcId format,
                                                      std::uint64_t options, ObjcId metrics, ObjcId views) {
    ObjcId result = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "array");
    if (!format || !views) return result;
    const auto metric = [metrics](std::string_view key) -> std::optional<double> {
        if (!metrics) return {};
        ObjcId number = objc_send_name<ObjcId>(metrics, "objectForKey:", nsstring_from_utf8(std::string(key)));
        if (!number) return {};
        return objc_send_name<double>(number, "doubleValue");
    };
    auto rules = layout::parse_visual_format(nsstring_to_utf8(format), options, metric);
    auto resolve = [views](const std::string& key) {
        return layout_view(objc_send_name<ObjcId>(views, "objectForKey:", nsstring_from_utf8(key)));
    };
    for (const auto& rule : rules) {
        ObjcId a = rule.first == "|" ? nullptr : resolve(rule.first);
        ObjcId b = rule.second.empty() || rule.second == "|" ? nullptr : resolve(rule.second);
        if (rule.first == "|" && b) a = reinterpret_cast<NSViewObj*>(b)->superview;
        if (rule.second == "|" && a) b = reinterpret_cast<NSViewObj*>(a)->superview;
        if (!a || (!rule.second.empty() && !b)) continue;
        ObjcId c = nslayoutconstraint_constraintWithItem(
            nullptr, nullptr, a, rule.first_attribute, rule.relation, b, rule.second_attribute,
            1.0, rule.constant);
        if (c) {
            nslayoutconstraint_setPriority(c, nullptr, static_cast<float>(rule.priority));
            objc_send_name<void>(result, "addObject:", c);
        }
    }
    return result;
}
void nslayoutguide_dtor(ObjcId obj) {
    auto* g = reinterpret_cast<NSLayoutGuideObj*>(obj);
    compat_weak_store(&g->owner, nullptr);
}
ObjcId nslayoutguide_owningView(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSLayoutGuideObj*>(self)->owner;
}
DarwinRect nslayoutguide_layoutFrame(ObjcId self, ObjcSel) {
    auto* g = reinterpret_cast<NSLayoutGuideObj*>(self);
    if (g->owner) {
        auto* v = reinterpret_cast<NSViewObj*>(g->owner);
        const auto& s = v->safe_insets;
        const bool flipped = view_flipped(g->owner);
        return {{s.left, flipped ? s.top : s.bottom},
                {std::max(0.0, v->frame.size.width - s.left - s.right),
                 std::max(0.0, v->frame.size.height - s.top - s.bottom)}};
    }
    return DarwinRect{{0, 0}, {0, 0}};
}
ObjcId nsview_safeAreaLayoutGuide(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (!v->safe_area_guide && g_cls_nslayoutguide) {
        ObjcId guide = finn_objc_alloc_object(g_cls_nslayoutguide,
                                              sizeof(NSLayoutGuideObj));
        if (guide) {
            compat_weak_store(&reinterpret_cast<NSLayoutGuideObj*>(guide)->owner, self);
            v->safe_area_guide = guide;
        }
    }
    return v->safe_area_guide;
}

// --- NSView/NSButton appearance & accessibility storage --------------------
// These setters store real values (read back by getters, as AppKit
// guarantees); image/tint are applied to the Qt widget where it exists.
static void nsview_set_owned_string(std::string** slot, ObjcId value) {
    if (!*slot) *slot = new std::string();
    **slot = nsstring_to_utf8(value);
}
static ObjcId nsview_string_field(ObjcId self, std::string* NSViewObj::*field) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    return nsstring_from_utf8(v->*field ? *(v->*field) : "");
}
static void nsview_set_owned_id(ObjcId* slot, ObjcId value) {
    if (*slot == value) return;
    finn_objc_retain(value);
    finn_objc_release(*slot);
    *slot = value;
}

#ifdef FINN_DARWIN_QT6
QImage image_pixels(const NSImageObj& image, const QColor& tint) {
    const auto& bitmap = *image.bitmap;
    QImage pixels(bitmap.rgba.data(), int(bitmap.width), int(bitmap.height),
                  int(bitmap.width * 4), QImage::Format_RGBA8888);
    pixels = pixels.copy();
    if (image.is_template) {
        QPainter paint(&pixels);
        paint.setCompositionMode(QPainter::CompositionMode_SourceIn);
        paint.fillRect(pixels.rect(), tint);
    }
    return pixels;
}
#endif

void update_button_image(NSViewObj* v) {
#ifdef FINN_DARWIN_QT6
    auto* button = qobject_cast<QPushButton*>(v->widget);
    if (!button) return;
    QIcon icon;
    for (auto state : {QIcon::Off, QIcon::On}) {
        auto obj = state == QIcon::Off ? v->image : v->alternate_image;
        if (!finn_objc_isKindOfClass(obj, g_cls_nsimage)) continue;
        const auto* image = reinterpret_cast<NSImageObj*>(obj);
        if (image->path && !image->path->empty())
            icon.addFile(QString::fromStdString(*image->path), {}, QIcon::Normal, state);
        if (!image->bitmap) continue;
        QColor tint = button->palette().buttonText().color();
        if (finn_objc_isKindOfClass(v->content_tint_color, g_cls_nscolor))
            tint = resolved_color(*reinterpret_cast<NSColorObj*>(v->content_tint_color));
        QImage pixels = image_pixels(*image, tint);
        pixels.setDevicePixelRatio(image->bitmap->scale);
        icon.addPixmap(QPixmap::fromImage(pixels), QIcon::Normal, state);
        if (state == QIcon::Off)
            button->setIconSize(QSize(int(std::lround(image->size.width)),
                                      int(std::lround(image->size.height))));
    }
    button->setIcon(icon);
#else
    (void)v;
#endif
}

void nsbutton_setBordered(ObjcId self, ObjcSel, signed char bordered) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->borderless = !bordered;
#ifdef FINN_DARWIN_QT6
    if (auto* button = qobject_cast<QPushButton*>(v->widget)) {
        button->setFlat(!bordered);
        button->setStyleSheet(bordered ? QString() : QStringLiteral(
            "QPushButton { border: 0; padding: 0; background: transparent; }"
            "QPushButton:hover, QPushButton:checked { background: palette(midlight); }"
            "QPushButton:pressed { background: palette(mid); }"));
    }
#endif
}
signed char nsbutton_isBordered(ObjcId self, ObjcSel) {
    return !reinterpret_cast<NSViewObj*>(self)->borderless;
}

void nsbutton_setImage(ObjcId self, ObjcSel, ObjcId image) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
        std::fprintf(stderr, "finn-darwin[status-debug]: button setImage: %p\n",
                     (void*)image);
    }
    nsview_set_owned_id(&v->image, image);
    update_button_image(v);
}
ObjcId nsbutton_image(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->image;
}
void nsbutton_setAlternateImage(ObjcId self, ObjcSel, ObjcId image) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    nsview_set_owned_id(&v->alternate_image, image);
    update_button_image(v);
}
ObjcId nsbutton_alternateImage(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->alternate_image;
}
void nsbutton_setKeyEquivalent(ObjcId self, ObjcSel, ObjcId key) {
    nsview_set_owned_string(&reinterpret_cast<NSViewObj*>(self)->key_equivalent, key);
#ifdef FINN_DARWIN_QT6
    if (auto* button = qobject_cast<QPushButton*>(reinterpret_cast<NSViewObj*>(self)->widget))
        button->setDefault(nsstring_to_utf8(key) == "\r");
#endif
}
ObjcId nsbutton_keyEquivalent(ObjcId self, ObjcSel) {
    return nsview_string_field(self, &NSViewObj::key_equivalent);
}
void nsbutton_setKeyEquivalentModifierMask(ObjcId self, ObjcSel, std::uint64_t mask) {
    reinterpret_cast<NSViewObj*>(self)->key_equivalent_modifier_mask = mask;
}
std::uint64_t nsbutton_keyEquivalentModifierMask(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->key_equivalent_modifier_mask;
}
void nsbutton_setContentTintColor(ObjcId self, ObjcSel, ObjcId color) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    nsview_set_owned_id(&v->content_tint_color, color);
    update_button_image(v);
}
ObjcId nsbutton_contentTintColor(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->content_tint_color;
}

void nsview_setToolTip(ObjcId self, ObjcSel, ObjcId tip) {
    nsview_set_owned_string(&reinterpret_cast<NSViewObj*>(self)->tool_tip, tip);
}
ObjcId nsview_toolTip(ObjcId self, ObjcSel) {
    return nsview_string_field(self, &NSViewObj::tool_tip);
}
void nsview_setAccessibilityLabel(ObjcId self, ObjcSel, ObjcId label) {
    nsview_set_owned_string(&reinterpret_cast<NSViewObj*>(self)->accessibility_label, label);
}
ObjcId nsview_accessibilityLabel(ObjcId self, ObjcSel) {
    return nsview_string_field(self, &NSViewObj::accessibility_label);
}
void nsview_setAccessibilityHelp(ObjcId self, ObjcSel, ObjcId help) {
    nsview_set_owned_string(&reinterpret_cast<NSViewObj*>(self)->accessibility_help, help);
}
ObjcId nsview_accessibilityHelp(ObjcId self, ObjcSel) {
    return nsview_string_field(self, &NSViewObj::accessibility_help);
}
void nsview_setMenu(ObjcId self, ObjcSel, ObjcId menu) {
    nsview_set_owned_id(&reinterpret_cast<NSViewObj*>(self)->menu, menu);
}
ObjcId nsview_menu(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->menu;
}
void nsview_addConstraints(ObjcId self, ObjcSel, ObjcId constraints) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (!v || !constraints) return;
    std::int64_t count = 0;
    if (finn_objc_respondsToSelector(constraints, finn_sel_registerName("count"))) {
        count = objc_send_name<std::int64_t>(constraints, "count");
    }
    for (std::int64_t i = 0; i < count; ++i) {
        ObjcId c = objc_send_name<ObjcId>(constraints, "objectAtIndex:", i);
        if (c) nsview_addConstraint(self, nullptr, c);
    }
}
ObjcId nsview_constraints(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    ObjcId arr = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "array");
    if (v && v->constraints) {
        for (ObjcId c : *v->constraints) objc_send_name<void>(arr, "addObject:", c);
    }
    return finn_objc_autorelease(arr);
}

// --- NSViewController identifier ---
ObjcId controller_title(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewControllerObj*>(self)->title;
}

void controller_set_title(ObjcId self, ObjcSel, ObjcId title) {
    nsview_set_owned_id(&reinterpret_cast<NSViewControllerObj*>(self)->title, title);
}

ObjcId controller_children(ObjcId self, ObjcSel) {
    const auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    return c->children ? c->children :
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray")), "array");
}

ObjcId controller_parent(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewControllerObj*>(self)->parent;
}

void controller_set_children(ObjcId self, ObjcSel, ObjcId children) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    auto count = objc_send_name<std::size_t>(children, "count");
    if (count > 1024) return;
    std::vector<ObjcId> items;
    std::unordered_set<ObjcId> seen;
    for (auto p = self; p; p = controller_parent(p, nullptr)) seen.insert(p);
    for (std::size_t i = 0; i < count; ++i) {
        auto child = objc_send_name<ObjcId>(children, "objectAtIndex:", i);
        if (!finn_objc_isKindOfClass(child, g_cls_nsviewcontroller) || !seen.insert(child).second) return;
        auto parent = controller_parent(child, nullptr);
        if (parent && parent != self) return;
        items.push_back(child);
    }
    auto snapshot = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray")),
                                           "arrayWithObjects:count:", items.data(), items.size());
    if (!snapshot) return;
    for (std::size_t i = 0, n = objc_send_name<std::size_t>(c->children, "count"); i < n; ++i) {
        auto previous = objc_send_name<ObjcId>(c->children, "objectAtIndex:", i);
        if (previous) compat_weak_store(&reinterpret_cast<NSViewControllerObj*>(previous)->parent, nullptr);
    }
    finn_objc_release(c->children);
    c->children = snapshot;
    for (auto child : items) compat_weak_store(&reinterpret_cast<NSViewControllerObj*>(child)->parent, self);
}

void controller_default_lifecycle(ObjcId, ObjcSel) {}

// A popup button owns its menu. Tags can be assigned after populating
// the titles, so resolve the selected item at the point of use.
ObjcId popup_item(ObjcId self, ObjcSel, std::intptr_t index) {
    return nsmenu_itemAtIndex(reinterpret_cast<NSViewObj*>(self)->menu, nullptr, index);
}
std::intptr_t popup_count(ObjcId self, ObjcSel) {
    return nsmenu_numberOfItems(reinterpret_cast<NSViewObj*>(self)->menu, nullptr);
}
std::intptr_t popup_selected_index(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->selected_index;
}
ObjcId popup_selected(ObjcId self, ObjcSel) {
    return popup_item(self, nullptr, popup_selected_index(self, nullptr));
}
std::intptr_t popup_selected_tag(ObjcId self, ObjcSel) {
    auto* item = reinterpret_cast<NSMenuItemObj*>(popup_selected(self, nullptr));
    return item ? item->tag : 0;
}
void popup_select_index(ObjcId self, ObjcSel, std::intptr_t index) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (index < -1 || index >= popup_count(self, nullptr)) return;
    v->selected_index = index;
#ifdef FINN_DARWIN_QT6
    if (auto* combo = qobject_cast<QComboBox*>(v->widget)) combo->setCurrentIndex(int(index));
#endif
}
signed char popup_select_tag(ObjcId self, ObjcSel, std::intptr_t tag) {
    for (std::intptr_t i = 0, count = popup_count(self, nullptr); i < count; ++i) {
        if (reinterpret_cast<NSMenuItemObj*>(popup_item(self, nullptr, i))->tag == tag) {
            popup_select_index(self, nullptr, i);
            return 1;
        }
    }
    return 0;
}
ObjcId popup_init(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    init_view_defaults(v, frame);
    v->selected_index = -1;
    v->menu = nsmenu_init(finn_objc_alloc_object(g_cls_nsmenu), nullptr);
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* combo = new QComboBox;
    v->widget = combo;
    combo->setSizeAdjustPolicy(QComboBox::AdjustToContents);
    QObject::connect(combo, &QComboBox::activated, [v, self](int index) {
        v->selected_index = index;
        commit_control_number(self, "selectedIndex", index);
        commit_control_number(self, "selectedTag", popup_selected_tag(self, nullptr));
        if (v->target && v->action) objc_send<void>(v->target, v->action, self);
    });
#endif
    return self;
}
void popup_add_title(ObjcId self, ObjcSel, ObjcId title) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    auto item = nsmenu_addItemWithTitleActionKey(v->menu, nullptr, title, nullptr, nullptr);
    if (!item) return;
    reinterpret_cast<NSMenuItemObj*>(item)->validate_action = false;
#ifdef FINN_DARWIN_QT6
    if (auto* combo = qobject_cast<QComboBox*>(v->widget))
        combo->addItem(QString::fromStdString(nsstring_to_utf8(title)));
#endif
    if (popup_count(self, nullptr) == 1) popup_select_index(self, nullptr, 0);
}
void popup_add_titles(ObjcId self, ObjcSel, ObjcId titles) {
    const std::size_t n = objc_send_name<std::size_t>(titles, "count");
    for (std::size_t i = 0; i < n; ++i)
        popup_add_title(self, nullptr, objc_send_name<ObjcId>(titles, "objectAtIndex:", i));
}

void update_menu_icon([[maybe_unused]] NSMenuItemObj* item) {
#ifdef FINN_DARWIN_QT6
    if (!item->qaction) return;
    QIcon icon;
    auto* image = reinterpret_cast<NSImageObj*>(item->image);
    if (image && image->bitmap)
        icon = QIcon(QPixmap::fromImage(image_pixels(*image, QApplication::palette().windowText().color())));
    else if (image && image->path) icon = QIcon(QString::fromStdString(*image->path));
    item->qaction->setIcon(icon);
    item->qaction->setIconVisibleInMenu(item->preferred_visibility != 2);
#endif
}

struct Segment {
    ObjcId label = nullptr;
    ObjcId image = nullptr;
    double width = 0;
    bool enabled = true;
#ifdef FINN_DARWIN_QT6
    QPushButton* button = nullptr;
#endif
};

struct SegmentedControl {
    NSViewObj view;
    std::vector<Segment>* entries;
    bool momentary;
};

std::intptr_t segment_count(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<SegmentedControl*>(self);
    return v->entries ? std::intptr_t(v->entries->size()) : 0;
}

Segment* segment_at(ObjcId self, std::intptr_t index) {
    if (index < 0 || index >= segment_count(self, nullptr)) return nullptr;
    return &(*reinterpret_cast<SegmentedControl*>(self)->entries)[std::size_t(index)];
}

void segment_select(ObjcId self, ObjcSel, std::intptr_t index) {
    if (index < -1 || index >= segment_count(self, nullptr)) return;
    auto* c = reinterpret_cast<SegmentedControl*>(self);
    c->view.selected_index = index;
#ifdef FINN_DARWIN_QT6
    for (std::intptr_t i = 0; i < segment_count(self, nullptr); ++i) {
        auto* part = segment_at(self, i);
        if (part->button) part->button->setChecked(i == index && !c->momentary);
    }
#endif
}

void segment_set_width(ObjcId self, ObjcSel, double width, std::intptr_t index) {
    auto* part = segment_at(self, index);
    if (!part || !(width >= 0 && width <= 16384)) return;
    part->width = width;
#ifdef FINN_DARWIN_QT6
    if (width > 0) part->button->setFixedWidth(qRound(width));
    else {
        part->button->setMinimumWidth(0);
        part->button->setMaximumWidth(QWIDGETSIZE_MAX);
    }
#endif
}

#ifdef FINN_DARWIN_QT6
void refresh_segments(ObjcId self) {
    auto* c = reinterpret_cast<SegmentedControl*>(self);
    if (!c->entries) return;
    for (const auto& part : *c->entries) {
        if (!part.image) continue;
        const auto* image = reinterpret_cast<NSImageObj*>(part.image);
        auto* button = part.button;
        QIcon icon;
        if (image->bitmap) {
            auto tint = button->palette().buttonText().color();
            icon = QIcon(QPixmap::fromImage(image_pixels(*image, tint)));
        } else if (image->path) icon = QIcon(QString::fromStdString(*image->path));
        auto text = QString::fromStdString(nsstring_to_utf8(image->description));
        button->setAccessibleName(text);
        button->setToolTip(text);
        button->setText(icon.isNull() ? text : QString());
        button->setIcon(icon);
        const auto size = image->size;
        if (size.width > 0 && size.height > 0 && size.width <= 4096 && size.height <= 4096)
            button->setIconSize(QSize(qRound(size.width), qRound(size.height)));
    }
}
#endif

ObjcId segmented_control(ObjcId cls, ObjcSel cmd, ObjcId entries, std::intptr_t mode,
                         ObjcId target, ObjcSel action) {
    const auto n = objc_send_name<std::size_t>(entries, "count");
    if (!n || n > 256 || (mode != 0 && mode != 2)) {
        std::fprintf(stderr, "finn-darwin: unavailable segmented control (%zu entries, mode %ld)\n",
                     n, static_cast<long>(mode));
        return nullptr;
    }
    auto obj = finn_objc_alloc_object(reinterpret_cast<ObjcClass*>(cls));
    auto* c = reinterpret_cast<SegmentedControl*>(obj);
    init_view_defaults(&c->view, {});
    c->entries = new std::vector<Segment>(n);
    c->momentary = mode == 2;
    c->view.selected_index = -1;
    nscontrol_setTarget(obj, nullptr, target);
    nscontrol_setAction(obj, nullptr, action);
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    c->view.widget = new QWidget;
    c->view.widget->setObjectName(QStringLiteral("finn_guest_segments"));
    auto* row = new QHBoxLayout(c->view.widget);
    row->setContentsMargins(0, 0, 0, 0);
    row->setSpacing(1);
#endif
    const bool images = std::string_view(finn_sel_getName(cmd)).starts_with("segmentedControlWithImages:");
    for (std::size_t i = 0; i < n; ++i) {
        auto obj_at = objc_send_name<ObjcId>(entries, "objectAtIndex:", i);
        auto& part = (*c->entries)[i];
        if (images && finn_objc_isKindOfClass(obj_at, g_cls_nsimage)) part.image = finn_objc_retain(obj_at);
        else if (!images) part.label = finn_objc_retain(obj_at);
        else part.enabled = false;
#ifdef FINN_DARWIN_QT6
        auto* button = new QPushButton(QString::fromStdString(nsstring_to_utf8(part.label)).replace("&", "&&"));
        part.button = button;
        button->setCheckable(!c->momentary);
        button->setEnabled(part.enabled);
        button->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Expanding);
        row->addWidget(button, 1);
        QObject::connect(button, &QPushButton::clicked, [obj, c, i] {
            finn_objc_retain(obj);
            segment_select(obj, nullptr, std::intptr_t(i));
            if (!c->momentary) commit_control_number(obj, "selectedIndex", std::intptr_t(i));
            if (c->view.target && c->view.action) objc_send<void>(c->view.target, c->view.action, obj);
            if (c->momentary) segment_select(obj, nullptr, -1);
            finn_objc_release(obj);
        });
#endif
    }
#ifdef FINN_DARWIN_QT6
    refresh_segments(obj);
#endif
    return finn_objc_autorelease(obj);
}

DarwinSize segment_intrinsic_size(ObjcId self, ObjcSel) {
    DarwinSize size{};
    for (std::intptr_t i = 0; i < segment_count(self, nullptr); ++i) {
        auto* part = segment_at(self, i);
        size.width += i ? 1 : 0;
#ifdef FINN_DARWIN_QT6
        auto hint = part->button->sizeHint();
        size.width += part->width > 0 ? part->width : hint.width();
        size.height = std::max(size.height, double(hint.height()));
#else
        if (!part->width) return {-1, -1};
        size.width += part->width;
        size.height = -1;
#endif
    }
    return size;
}

void register_segments() {
    auto* cls = finn_objc_allocateClassPair(g_cls_nscontrol, "NSSegmentedControl", sizeof(SegmentedControl));
    cls->cpp_destructor = [](ObjcId obj) {
        auto* c = reinterpret_cast<SegmentedControl*>(obj);
        if (c->entries) {
            for (const auto& part : *c->entries) {
                finn_objc_release(part.image);
                finn_objc_release(part.label);
            }
            delete c->entries;
        }
        nsview_dtor(obj);
    };
    for (auto name : {"segmentedControlWithImages:trackingMode:target:action:",
                      "segmentedControlWithLabels:trackingMode:target:action:"})
        finn_class_addClassMethod(cls, finn_sel_registerName(name), to_imp(&segmented_control));
    auto add = [cls](const char* name, auto fn) {
        finn_class_addMethod(cls, finn_sel_registerName(name), to_imp(fn));
    };
    add("intrinsicContentSize", &segment_intrinsic_size);
    add("segmentCount", &segment_count);
    add("selectedSegment", +[](ObjcId s, ObjcSel) {
        return reinterpret_cast<SegmentedControl*>(s)->view.selected_index;
    });
    add("setSelectedSegment:", &segment_select);
    add("setWidth:forSegment:", &segment_set_width);
    add("widthForSegment:", +[](ObjcId s, ObjcSel, std::intptr_t index) {
        auto* part = segment_at(s, index);
        return part ? part->width : 0.;
    });
    add("labelForSegment:", +[](ObjcId s, ObjcSel, std::intptr_t index) {
        auto* part = segment_at(s, index);
        return part ? part->label : nullptr;
    });
    add("imageForSegment:", +[](ObjcId s, ObjcSel, std::intptr_t index) {
        auto* part = segment_at(s, index);
        return part ? part->image : nullptr;
    });
    add("isEnabledForSegment:", +[](ObjcId s, ObjcSel, std::intptr_t index) -> signed char {
        auto* part = segment_at(s, index);
        return part && part->enabled;
    });
    add("setEnabled:forSegment:", +[](ObjcId s, ObjcSel, signed char value, std::intptr_t index) {
        if (auto* part = segment_at(s, index)) {
            part->enabled = value != 0;
#ifdef FINN_DARWIN_QT6
            part->button->setEnabled(part->enabled);
#endif
        }
    });
    finn_objc_registerClassPair(cls);
}

struct ArrayController {
    ObjcObject base;
    ObjcId content;
};

ObjcId array_content(ObjcId self, ObjcSel) {
    return reinterpret_cast<ArrayController*>(self)->content;
}

void set_array_content(ObjcId self, ObjcSel, ObjcId value) {
    auto* controller = reinterpret_cast<ArrayController*>(self);
    if (value && !finn_objc_isKindOfClass(value, finn_objc_getClass("NSArray"))) {
        std::fprintf(stderr, "finn-darwin: NSArrayController requires array content\n");
        value = nullptr;
    }
    auto* previous = controller->content;
    controller->content = finn_objc_retain(value);
    finn_objc_release(previous);
    notify_bound_property(self, "arrangedObjects", value);
}

void popup_clear(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    auto* menu = reinterpret_cast<NSMenuObj*>(v->menu);
    if (menu && menu->items) {
        for (auto* item : *menu->items) finn_objc_release(item);
        menu->items->clear();
    }
    v->selected_index = -1;
#ifdef FINN_DARWIN_QT6
    if (auto* combo = qobject_cast<QComboBox*>(v->widget)) combo->clear();
#endif
}

void popup_select_title(ObjcId self, ObjcSel, ObjcId title) {
    const auto text = nsstring_to_utf8(title);
    for (std::intptr_t i = 0, count = popup_count(self, nullptr); i < count; ++i) {
        auto* item = reinterpret_cast<NSMenuItemObj*>(popup_item(self, nullptr, i));
        if (item->title && *item->title == text) {
            popup_select_index(self, nullptr, i);
            return;
        }
    }
}

ObjcId popup_title(ObjcId self, ObjcSel) {
    auto* item = popup_selected(self, nullptr);
    return item ? nsmenuitem_title(item, nullptr) : nullptr;
}

void register_menu_controls() {
    auto* popup = finn_objc_allocateClassPair(g_cls_nsbutton, "NSPopUpButton");
    auto method = [](ObjcClass* cls, const char* name, auto fn) {
        finn_class_addMethod(cls, finn_sel_registerName(name), to_imp(fn));
    };
    auto* array = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"),
                                             "NSArrayController", sizeof(ArrayController));
    array->cpp_destructor = +[](ObjcId obj) { finn_objc_release(array_content(obj, nullptr)); };
    method(array, "content", &array_content);
    method(array, "contentArray", &array_content);
    method(array, "arrangedObjects", &array_content);
    method(array, "setContent:", &set_array_content);
    method(array, "setContentArray:", &set_array_content);
    finn_objc_registerClassPair(array);

    method(popup, "initWithFrame:", &popup_init);
    method(popup, "removeAllItems", &popup_clear);
    method(popup, "selectItemWithTitle:", &popup_select_title);
    method(popup, "setTitle:", &popup_select_title);
    method(popup, "title", &popup_title);
    method(popup, "titleOfSelectedItem", &popup_title);
    method(popup, "itemAtIndex:", &popup_item);
    method(popup, "numberOfItems", &popup_count);
    method(popup, "addItemWithTitle:", &popup_add_title);
    method(popup, "addItemsWithTitles:", &popup_add_titles);
    method(popup, "selectedItem", &popup_selected);
    method(popup, "selectedTag", &popup_selected_tag);
    method(popup, "indexOfSelectedItem", &popup_selected_index);
    method(popup, "selectItemAtIndex:", &popup_select_index);
    method(popup, "selectItemWithTag:", &popup_select_tag);
    finn_objc_registerClassPair(popup);

    method(g_cls_nsmenuitem, "tag", +[](ObjcId s, ObjcSel) {
        return reinterpret_cast<NSMenuItemObj*>(s)->tag;
    });
    method(g_cls_nsmenuitem, "setTag:", +[](ObjcId s, ObjcSel, std::intptr_t tag) {
        reinterpret_cast<NSMenuItemObj*>(s)->tag = tag;
    });
    method(g_cls_nsmenuitem, "isSeparatorItem", +[](ObjcId s, ObjcSel) -> signed char {
        return reinterpret_cast<NSMenuItemObj*>(s)->is_separator;
    });
    method(g_cls_nsmenuitem, "image", +[](ObjcId s, ObjcSel) {
        return reinterpret_cast<NSMenuItemObj*>(s)->image;
    });
    method(g_cls_nsmenuitem, "setImage:", +[](ObjcId s, ObjcSel, ObjcId image) {
        if (image && !finn_objc_isKindOfClass(image, g_cls_nsimage)) return;
        auto* item = reinterpret_cast<NSMenuItemObj*>(s);
        nsview_set_owned_id(&item->image, image);
        update_menu_icon(item);
    });
    method(g_cls_nsmenuitem, "preferredImageVisibility", +[](ObjcId s, ObjcSel) {
        return reinterpret_cast<NSMenuItemObj*>(s)->preferred_visibility;
    });
    method(g_cls_nsmenuitem, "setPreferredImageVisibility:", +[](ObjcId s, ObjcSel, std::intptr_t value) {
        auto* item = reinterpret_cast<NSMenuItemObj*>(s);
        item->preferred_visibility = value;
        update_menu_icon(item);
    });
}

void nsviewcontroller_setIdentifier(ObjcId self, ObjcSel, ObjcId identifier) {
    auto* c = reinterpret_cast<NSViewControllerObj*>(self);
    if (c->identifier != identifier) {
        finn_objc_retain(identifier);
        finn_objc_release(c->identifier);
        c->identifier = identifier;
    }
}
ObjcId nsviewcontroller_identifier(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewControllerObj*>(self)->identifier;
}

// --- NSTableColumn / NSTableView (column storage; no renderer) -------------
void nstablecolumn_dtor(ObjcId obj) {
    auto* c = reinterpret_cast<NSTableColumnObj*>(obj);
    finn_objc_release(c->identifier);
    c->identifier = nullptr;
    delete c->title;
    c->title = nullptr;
}
ObjcId nstablecolumn_init(ObjcId self, ObjcSel) { return self; }
ObjcId nstablecolumn_initWithIdentifier(ObjcId self, ObjcSel, ObjcId identifier) {
    auto* c = reinterpret_cast<NSTableColumnObj*>(self);
    finn_objc_retain(identifier);
    finn_objc_release(c->identifier);
    c->identifier = identifier;
    return self;
}
void nstablecolumn_setIdentifier(ObjcId self, ObjcSel, ObjcId identifier) {
    auto* c = reinterpret_cast<NSTableColumnObj*>(self);
    if (c->identifier != identifier) {
        finn_objc_retain(identifier);
        finn_objc_release(c->identifier);
        c->identifier = identifier;
    }
}
ObjcId nstablecolumn_identifier(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableColumnObj*>(self)->identifier;
}
void nstablecolumn_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* c = reinterpret_cast<NSTableColumnObj*>(self);
    if (!c->title) c->title = new std::string();
    *c->title = nsstring_to_utf8(title);
}
ObjcId nstablecolumn_title(ObjcId self, ObjcSel) {
    auto* c = reinterpret_cast<NSTableColumnObj*>(self);
    return nsstring_from_utf8(c->title ? *c->title : "");
}
void nstablecolumn_setWidth(ObjcId self, ObjcSel, double width) {
    reinterpret_cast<NSTableColumnObj*>(self)->width = width;
}
double nstablecolumn_width(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableColumnObj*>(self)->width;
}

void nstableview_dtor(ObjcId obj) {
    auto* t = reinterpret_cast<NSTableViewObj*>(obj);
    if (t->columns) {
        for (ObjcId col : *t->columns) finn_objc_release(col);
        delete t->columns;
        t->columns = nullptr;
    }
    finn_objc_release(t->delegate);
    finn_objc_release(t->data_source);
    t->delegate = nullptr;
    t->data_source = nullptr;
}
void nstableview_addTableColumn(ObjcId self, ObjcSel, ObjcId column) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (!t || !column) return;
    if (!t->columns) t->columns = new std::vector<ObjcId>();
    t->columns->push_back(finn_objc_retain(column));
}
void nstableview_removeTableColumn(ObjcId self, ObjcSel, ObjcId column) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (!t || !t->columns) return;
    auto& vec = *t->columns;
    vec.erase(std::remove(vec.begin(), vec.end(), column), vec.end());
}
ObjcId nstableview_tableColumns(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    ObjcId arr = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "array");
    if (t && t->columns) {
        for (ObjcId col : *t->columns) objc_send_name<void>(arr, "addObject:", col);
    }
    return finn_objc_autorelease(arr);
}
std::int64_t nstableview_numberOfColumns(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    return (t && t->columns) ? static_cast<std::int64_t>(t->columns->size()) : 0;
}
void nstableview_setDelegate(ObjcId self, ObjcSel, ObjcId delegate) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (t->delegate != delegate) {
        finn_objc_retain(delegate);
        finn_objc_release(t->delegate);
        t->delegate = delegate;
    }
}
ObjcId nstableview_delegate(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->delegate;
}
void nstableview_setDataSource(ObjcId self, ObjcSel, ObjcId source) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (t->data_source != source) {
        finn_objc_retain(source);
        finn_objc_release(t->data_source);
        t->data_source = source;
    }
}
ObjcId nstableview_dataSource(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->data_source;
}
std::int64_t nstableview_numberOfRows(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (t->data_source &&
        finn_objc_respondsToSelector(t->data_source,
                                     finn_sel_registerName("numberOfRowsInTableView:"))) {
        return objc_send_name<std::int64_t>(t->data_source, "numberOfRowsInTableView:", self);
    }
    return 0;
}
void nstableview_reloadData(ObjcId self, ObjcSel) {
    // No renderer yet: querying the data source count is the observable
    // part guests depend on; rows are not drawn by the bridge.
    (void)nstableview_numberOfRows(self, nullptr);
}
void nstableview_scrollRowToVisible(ObjcId self, ObjcSel, std::int64_t row) {
    reinterpret_cast<NSTableViewObj*>(self)->scroll_row = row;
}
void nstableview_setAllowsColumnResizing(ObjcId self, ObjcSel, signed char allow) {
    reinterpret_cast<NSTableViewObj*>(self)->allows_column_resizing = allow != 0;
}
signed char nstableview_allowsColumnResizing(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->allows_column_resizing ? 1 : 0;
}
void nstableview_setDoubleAction(ObjcId self, ObjcSel, ObjcSel action) {
    reinterpret_cast<NSTableViewObj*>(self)->double_action = action;
}
ObjcSel nstableview_doubleAction(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->double_action;
}
void nstableview_setBackgroundColor(ObjcId self, ObjcSel, ObjcId color) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (t->background_color != color) {
        finn_objc_retain(color);
        finn_objc_release(t->background_color);
        t->background_color = color;
    }
}
ObjcId nstableview_backgroundColor(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->background_color;
}
void nstableview_setFloatsGroupRows(ObjcId self, ObjcSel, signed char value) {
    reinterpret_cast<NSTableViewObj*>(self)->floats_group_rows = value != 0;
}
signed char nstableview_floatsGroupRows(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->floats_group_rows ? 1 : 0;
}
void nstableview_setHeaderView(ObjcId self, ObjcSel, ObjcId header) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    if (t->header_view != header) {
        finn_objc_retain(header);
        finn_objc_release(t->header_view);
        t->header_view = header;
    }
}
ObjcId nstableview_headerView(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->header_view;
}
void nstableview_setIntercellSpacing(ObjcId self, ObjcSel, DarwinSize spacing) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    t->intercell_width = spacing.width;
    t->intercell_height = spacing.height;
}
DarwinSize nstableview_intercellSpacing(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTableViewObj*>(self);
    return {t->intercell_width, t->intercell_height};
}
void nstableview_setRefusesFirstResponder(ObjcId self, ObjcSel, signed char value) {
    reinterpret_cast<NSTableViewObj*>(self)->refuses_first_responder = value != 0;
}
signed char nstableview_refusesFirstResponder(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->refuses_first_responder ? 1 : 0;
}
void nstableview_setStyle(ObjcId self, ObjcSel, std::int64_t style) {
    reinterpret_cast<NSTableViewObj*>(self)->style = style;
}
std::int64_t nstableview_style(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSTableViewObj*>(self)->style;
}

// --- NSView bounds/window/autoresizing + NSButton cell & friends -----------
DarwinRect nsview_bounds(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    // The bridge has no scroll/bounds-origin state; bounds track frame size.
    return DarwinRect{{0, 0}, v->frame.size};
}
bool nsview_tree_contains(ObjcId root, ObjcId target) {
    if (!root || !target) return false;
    if (root == target) return true;
    auto* v = reinterpret_cast<NSViewObj*>(root);
    if (v->subviews) {
        for (ObjcId sub : *v->subviews) {
            if (nsview_tree_contains(sub, target)) return true;
        }
    }
    return false;
}
ObjcId nsview_window(ObjcId self, ObjcSel) {
    if (!g_shared_app) return nullptr;
    auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
    if (!app->windows) return nullptr;
    for (ObjcId candidate : *app->windows) {
        auto* w = reinterpret_cast<NSWindowObj*>(candidate);
        if (w->content_view && nsview_tree_contains(w->content_view, self)) {
            return candidate;
        }
        if (w->content_view == self) return candidate;
    }
    return nullptr;
}

layout::Insets nsview_safeAreaInsets(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->safe_insets;
}

void nsview_setAdditionalSafeAreaInsets(ObjcId self, ObjcSel, layout::Insets insets) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->safe_insets = insets;
    v->needs_layout = true;
}

void nsview_setHugging(ObjcId self, ObjcSel, float priority, std::int64_t orientation) {
    if (orientation >= 0 && orientation < 2 && priority > 0 && priority <= 1000)
        reinterpret_cast<NSViewObj*>(self)->hugging[orientation] = priority;
}
float nsview_hugging(ObjcId self, ObjcSel, std::int64_t orientation) {
    return reinterpret_cast<NSViewObj*>(self)->hugging[orientation == 1];
}
void nsview_setResistance(ObjcId self, ObjcSel, float priority, std::int64_t orientation) {
    if (orientation >= 0 && orientation < 2 && priority > 0 && priority <= 1000)
        reinterpret_cast<NSViewObj*>(self)->resistance[orientation] = priority;
}
float nsview_resistance(ObjcId self, ObjcSel, std::int64_t orientation) {
    return reinterpret_cast<NSViewObj*>(self)->resistance[orientation == 1];
}

DarwinSize nsview_intrinsicContentSize(ObjcId self, ObjcSel) {
#ifdef FINN_DARWIN_QT6
    auto* widget = reinterpret_cast<NSViewObj*>(self)->widget;
    if (qobject_cast<QLabel*>(widget) || qobject_cast<QAbstractButton*>(widget) ||
        qobject_cast<QComboBox*>(widget) ||
        qobject_cast<QLineEdit*>(widget) || qobject_cast<QDateEdit*>(widget)) {
        const auto hint = widget->sizeHint();
        if (auto* button = qobject_cast<QPushButton*>(widget);
            button && button->text().size() == 1 && button->icon().isNull()) {
            // The host desktop reserves a full word's width for dialog
            // buttons. A one-glyph action should fit beside its editor.
            return {double(std::max(26, button->fontMetrics().horizontalAdvance(button->text()) + 14)),
                    double(std::max(23, hint.height()))};
        }
        double height = hint.height();
        if (qobject_cast<QLabel*>(widget) && widget->font().pixelSize() > 0) {
            // Cocoa labels include leading even for fonts with a tight Qt line box.
            height = std::max(height, std::ceil(widget->font().pixelSize() * 1.2));
        }
        return {double(hint.width()), height};
    }
#else
    (void)self;
#endif
    return {-1, -1};
}

void nsview_invalidateIntrinsicContentSize(ObjcId self, ObjcSel) {
    invalidate_view_layout(self);
}

ObjcId nsview_superview(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->superview;
}

void nsview_setFrameSize(ObjcId self, ObjcSel sel, DarwinSize size) {
    nsview_setFrame(self, sel, {nsview_frame(self, nullptr).origin, size});
}
void nsview_setFrameOrigin(ObjcId self, ObjcSel sel, DarwinPoint point) {
    nsview_setFrame(self, sel, {point, nsview_frame(self, nullptr).size});
}

bool solve_view_tree(ObjcId root, DarwinSize available, DarwinSize* fit = nullptr) {
    if (!root) return false;
    std::vector<ObjcId> objects{root};
    std::map<ObjcId, int> indices{{root, 0}};
    std::vector<layout::View> views(1);
    bool constrained = false;
    for (std::size_t i = 0; i < objects.size(); ++i) {
        auto* v = reinterpret_cast<NSViewObj*>(objects[i]);
        constrained |= v->constraints && !v->constraints->empty();
        if (!v->subviews || v->grid) continue;
        for (auto child : *v->subviews) {
            if (objects.size() >= 1024) return false;
            if (!indices.emplace(child, int(objects.size())).second) continue;
            objects.push_back(child);
            views.emplace_back().parent = static_cast<int>(i);
        }
    }
    if (!constrained) return false;
    auto resolve = [&indices](ObjcId obj, std::int64_t attribute) -> layout::Item {
        ObjcId owner = layout_view(obj);
        auto it = indices.find(owner);
        if (it == indices.end()) return {};
        const auto insets = owner != obj ? nsview_safeAreaInsets(owner, nullptr) : layout::Insets{};
        layout::Item item{it->second, attribute, insets};
#ifdef FINN_DARWIN_QT6
        if (attribute == layout::firstBaseline || attribute == layout::lastBaseline) {
            if (const auto* widget = reinterpret_cast<NSViewObj*>(owner)->widget) {
                const auto metrics = widget->fontMetrics();
                item.baseline_from_center = 0.5 * (metrics.ascent() - metrics.descent());
            }
        }
#endif
        return item;
    };
    std::vector<layout::Constraint> constraints;
    for (std::size_t i = 0; i < objects.size(); ++i) {
        auto* v = reinterpret_cast<NSViewObj*>(objects[i]);
        auto& node = views[i];
        node.frame = {v->frame.origin.x, v->frame.origin.y, v->frame.size.width, v->frame.size.height};
        node.flipped = view_flipped(objects[i]);
        node.use_frame = v->translates_autoresizing;
        if (node.use_frame && node.parent >= 0) {
            const auto& parent = views[node.parent].frame;
            if (v->autoresizing_mask & 2) node.fixed_margins[0] = parent.width - node.frame.width;
            if (v->autoresizing_mask & 16) node.fixed_margins[1] = parent.height - node.frame.height;
        }
        node.hugging = {v->hugging[0], v->hugging[1]};
        node.resistance = {v->resistance[0], v->resistance[1]};
        const auto size = objc_send_name<DarwinSize>(objects[i], "intrinsicContentSize");
        node.intrinsic = {size.width, size.height};
        if (!v->constraints) continue;
        for (auto object : *v->constraints) {
            const auto* c = reinterpret_cast<NSLayoutConstraintObj*>(object);
            if (!c->owner) continue;
            auto a = resolve(c->first_item, c->first_attribute);
            auto b = resolve(c->second_item, c->second_attribute);
            if (a.view < 0 || (c->second_attribute && b.view < 0)) continue;
            constraints.push_back({a, b, c->constant, c->multiplier, int(c->relation), c->priority});
        }
    }
    views[0].frame = {0, 0, available.width, available.height};
    if (constraints.empty()) return false;
    if (!layout::solve(views, constraints)) {
        std::fprintf(stderr, "finn-darwin: unsupported or conflicting layout in %s (%zu constraints)\n",
                     root->isa->name.c_str(), constraints.size());
        return false;
    }
    if (fit) {
        *fit = {std::ceil(views[0].frame.width), std::ceil(views[0].frame.height)};
        return true;
    }
    for (std::size_t i = 0; i < objects.size(); ++i) {
        auto* v = reinterpret_cast<NSViewObj*>(objects[i]);
        const auto& f = views[i].frame;
        v->frame = {{f.x, f.y}, {f.width, f.height}};
        v->needs_layout = false;
#ifdef FINN_DARWIN_QT6
        if (i) {
            sync_qt_geometry(v, int(std::lround(views[views[i].parent].frame.height)));
        } else if (v->widget) {
            v->widget->resize(int(std::lround(f.width)), int(std::lround(f.height)));
        }
#endif
        if (v->grid) arrange_grid(objects[i]);
    }
    return true;
}

#ifdef FINN_DARWIN_QT6
void size_window_for_content(NSWindowObj* w, DarwinSize size) {
    // The previous panel's minimum still constrains resize until both
    // the inner stack and the main window have processed the new size.
    if (auto* central = w->window->centralWidget(); central && central->layout())
        central->layout()->activate();
    w->window->layout()->activate();
    const int toolbar = w->toolbar_widget ? w->toolbar_widget->sizeHint().height() : 0;
    w->window->resize(int(std::ceil(size.width)), int(std::ceil(size.height)) + 40 + toolbar);
}
#endif

void nswindow_set_toolbar(ObjcId self, ObjcSel, ObjcId toolbar) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    if (toolbar == w->toolbar) return;
    if (toolbar && !finn_objc_isKindOfClass(toolbar, finn_objc_getClass("NSToolbar"))) return;
    attach_toolbar(w->toolbar, nullptr);
    nsview_set_owned_id(&w->toolbar, toolbar);
    attach_toolbar(toolbar, self);
    refresh_window_toolbar(self);
#ifdef FINN_DARWIN_QT6
    if (w->window) size_window_for_content(w, w->frame.size);
#endif
}

void nswindow_layoutIfNeeded(ObjcId self, ObjcSel) {
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    // A zero requested dimension stays content-sized. The previous result
    // must not become a required constraint on the next pass.
    if (!w || !solve_view_tree(w->content_view, w->requested_size)) return;
    w->frame.size = reinterpret_cast<NSViewObj*>(w->content_view)->frame.size;
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        const auto& size = w->frame.size;
        // A compact content view may be narrower than the title and window
        // controls. Center the solved grid without stretching its outer margin.
        auto* root = reinterpret_cast<NSViewObj*>(w->content_view)->widget;
        auto* stack = w->window->findChild<QVBoxLayout*>(QStringLiteral("finn_guest_stack"));
        if (root && stack) {
            root->setFixedSize(int(std::ceil(size.width)), int(std::ceil(size.height)));
            stack->setAlignment(root, Qt::AlignCenter);
        }
        size_window_for_content(w, size);
    }
#endif
}

DarwinSize nsview_fittingSize(ObjcId self, ObjcSel) {
    DarwinSize fit{};
    if (solve_view_tree(self, {}, &fit)) return fit;
    const auto measured = objc_send_name<DarwinSize>(self, "intrinsicContentSize");
    const auto frame = nsview_frame(self, nullptr);
    return {measured.width >= 0 ? measured.width : frame.size.width,
            measured.height >= 0 ? measured.height : frame.size.height};
}

// Window frames in the bridge are content coordinates. The FinnOS title
// and toolbar live outside those coordinates in the surrounding Qt stack.
DarwinRect nswindow_frame_conversion(ObjcId, ObjcSel, DarwinRect rect) { return rect; }

void nswindow_setFrameOrigin(ObjcId self, ObjcSel, DarwinPoint origin) {
    if (!std::isfinite(origin.x) || !std::isfinite(origin.y) ||
        std::abs(origin.x) > 1e6 || std::abs(origin.y) > 1e6) return;
    auto* window = reinterpret_cast<NSWindowObj*>(self);
    window->frame.origin = origin;
#ifdef FINN_DARWIN_QT6
    // A Wayland toplevel's position belongs to the compositor.
    if (window->window && !QApplication::platformName().startsWith(QStringLiteral("wayland"))) {
        auto* screen = window->window->screen();
        if (screen) window->window->move(qRound(origin.x),
            screen->geometry().height() - qRound(origin.y) - window->window->height());
    }
#endif
}

void nswindow_setFrame(ObjcId self, ObjcSel, DarwinRect frame, signed char display) {
    const auto size = frame.size;
    if (!(size.width >= 0 && size.width <= 1e6 && size.height >= 0 && size.height <= 1e6)) return;
    auto* w = reinterpret_cast<NSWindowObj*>(self);
    w->requested_size = w->frame.size = size;
    if (w->content_view) {
        nsview_setFrameSize(w->content_view, nullptr, size);
        nswindow_layoutIfNeeded(self, nullptr);
    }
#ifdef FINN_DARWIN_QT6
    if (w->window) {
        size_window_for_content(w, w->frame.size);
        if (display) w->window->update();
    }
#else
    (void)display;
#endif
    nswindow_setFrameOrigin(self, nullptr, frame.origin);
}

void nsview_setNeedsLayout(ObjcId self, ObjcSel, signed char flag) {
    if (self) reinterpret_cast<NSViewObj*>(self)->needs_layout = (flag != 0);
}
signed char nsview_needsLayout(ObjcId self, ObjcSel) {
    return (self && reinterpret_cast<const NSViewObj*>(self)->needs_layout) ? 1 : 0;
}
void nsview_layoutSubtreeIfNeeded(ObjcId self, ObjcSel) {
    if (!self) return;
    if (auto window = nsview_window(self, nullptr)) {
        nswindow_layoutIfNeeded(window, nullptr);
    } else {
        auto root = self;
        while (auto parent = nsview_superview(root, nullptr)) root = parent;
        solve_view_tree(root, nsview_frame(root, nullptr).size);
    }
    reinterpret_cast<NSViewObj*>(self)->needs_layout = false;
}
void nsview_setDrawsBackground(ObjcId self, ObjcSel, signed char flag) {
    if (self) reinterpret_cast<NSViewObj*>(self)->draws_background = (flag != 0);
}
signed char nsview_drawsBackground(ObjcId self, ObjcSel) {
    return (self && reinterpret_cast<const NSViewObj*>(self)->draws_background) ? 1 : 0;
}
// Guests commonly send -close to a window reached through a view (and guest
// window subclasses whose superclass resolved to NSView in this runtime);
// close the containing window, which is the action the send intends.
void nsview_close(ObjcId self, ObjcSel) {
    if (!self) return;
    if (g_shared_app) {
        auto* app = reinterpret_cast<NSAppObj*>(g_shared_app);
        if (app->windows) {
            for (ObjcId candidate : *app->windows) {
                if (candidate == self) {
                    // Receiver is itself a window: NSWindow's close wins
                    // normal dispatch; send it explicitly here.
                    nswindow_close(self, nullptr);
                    return;
                }
            }
        }
    }
    if (ObjcId window = nsview_window(self, nullptr)) {
        objc_send_name<void>(window, "close");
    }
}

// Cocoa date fields hold an NSDate (an instant). Edit the local calendar
// components and preserve the time of day supplied by the guest.
struct DateField {
    NSViewObj view;
    ObjcId value;
    ObjcId locale;
    std::uintptr_t style;
    std::uintptr_t elements;
    bool bezeled;
    bool bordered;
};

void datefield_dtor(ObjcId self) {
    auto* field = reinterpret_cast<DateField*>(self);
    finn_objc_release(field->value);
    finn_objc_release(field->locale);
    nsview_dtor(self);
}

void datefield_set_value(ObjcId self, ObjcSel, ObjcId value) {
    if (!finn_objc_isKindOfClass(value, finn_objc_getClass("NSDate"))) return;
    auto* field = reinterpret_cast<DateField*>(self);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QDateEdit*>(field->view.widget)) {
        const double seconds = objc_send_name<double>(value, "timeIntervalSince1970");
        if (!std::isfinite(seconds) || seconds < -62135596800.0 || seconds >= 253402300800.0) return;
        const auto date = QDateTime::fromMSecsSinceEpoch(qRound64(seconds * 1000)).date();
        if (date < edit->minimumDate() || date > edit->maximumDate()) return;
        QSignalBlocker block(edit);
        edit->setDate(date);
    }
#endif
    nsview_set_owned_id(&field->value, value);
}

ObjcId datefield_value(ObjcId self, ObjcSel) {
    auto* field = reinterpret_cast<DateField*>(self);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QDateEdit*>(field->view.widget)) {
        edit->interpretText();
        const double epoch = objc_send_name<double>(field->value, "timeIntervalSince1970");
        auto local = QDateTime::fromMSecsSinceEpoch(qRound64(epoch * 1000));
        if (local.date() != edit->date()) {
            local.setDate(edit->date());
            if (!local.isValid()) return nullptr;
            auto* date = reinterpret_cast<ObjcId>(finn_objc_getClass("NSDate"));
            auto updated = objc_send_name<ObjcId>(date, "dateWithTimeIntervalSince1970:",
                                                  local.toMSecsSinceEpoch() / 1000.);
            finn_objc_release(field->value);
            field->value = updated;
        }
    }
#endif
    return field->value;
}

void datefield_set_locale(ObjcId self, ObjcSel, ObjcId value) {
    if (value && !finn_objc_isKindOfClass(value, finn_objc_getClass("NSLocale"))) return;
    auto* field = reinterpret_cast<DateField*>(self);
    nsview_set_owned_id(&field->locale, value);
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QDateEdit*>(field->view.widget)) {
        QLocale locale;
        if (value) locale = QLocale(QString::fromStdString(nsstring_to_utf8(
            objc_send_name<ObjcId>(value, "localeIdentifier"))));
        auto format = locale.dateFormat(QLocale::ShortFormat);
        if (!format.contains("yyyy")) format.replace("yy", "yyyy");
        edit->setLocale(locale);
        edit->setDisplayFormat(format);
    }
#endif
}

ObjcId datefield_init(ObjcId self, ObjcSel, DarwinRect frame) {
    auto* field = reinterpret_cast<DateField*>(self);
    init_view_defaults(&field->view, frame);
    field->elements = 0xe0;
    field->bezeled = true;
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    auto* edit = new QDateEdit();
    field->view.widget = edit;
    edit->setDateRange(QDate(1, 1, 1), QDate(9999, 12, 31));
    edit->setKeyboardTracking(false);
    edit->setStyleSheet(QStringLiteral(
        "QDateEdit { border: 1px solid palette(mid); border-radius: 5px; padding: 3px; }"
        "QDateEdit:focus { border-color: palette(highlight); }"));
#endif
    auto* date = reinterpret_cast<ObjcId>(finn_objc_getClass("NSDate"));
    field->value = objc_send_name<ObjcId>(date, "date");
    datefield_set_value(self, nullptr, field->value);
    datefield_set_locale(self, nullptr, objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSLocale")), "currentLocale"));
    return self;
}

void datefield_set_style(ObjcId self, ObjcSel, std::uintptr_t style) {
    auto* field = reinterpret_cast<DateField*>(self);
    if (style != 0 && style != 2) {
        std::fprintf(stderr, "finn-darwin: unsupported date picker style %zu\n", std::size_t(style));
        return;
    }
    field->style = style;
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QDateEdit*>(field->view.widget))
        edit->setButtonSymbols(style == 2 ? QAbstractSpinBox::NoButtons : QAbstractSpinBox::UpDownArrows);
#endif
}

void datefield_set_elements(ObjcId self, ObjcSel, std::uintptr_t elements) {
    auto* field = reinterpret_cast<DateField*>(self);
    if (elements != 0xe0) {
        std::fprintf(stderr, "finn-darwin: unsupported date picker elements %zu\n", std::size_t(elements));
        nscontrol_setEnabled(self, nullptr, 0);
        return;
    }
    field->elements = elements;
}

void datefield_set_frame(ObjcId self, ObjcSel sel, signed char value) {
    auto* field = reinterpret_cast<DateField*>(self);
    if (std::string_view(sel) == "setBezeled:") field->bezeled = value;
    else field->bordered = value;
#ifdef FINN_DARWIN_QT6
    if (auto* edit = qobject_cast<QDateEdit*>(field->view.widget))
        edit->setFrame(field->bezeled || field->bordered);
#endif
}

struct Popover {
    ObjcObject base;
    ObjcId controller;
    ObjcId appearance;
    std::intptr_t behavior;
    bool full_size;
    bool animates;
#ifdef FINN_DARWIN_QT6
    class PopoverPanel* panel;
#endif
};

#ifdef FINN_DARWIN_QT6
// An anchored panel stays inside its guest window. It shares the Wayland
// focus and input serial of the window, even when the shell sent the action.
class PopoverPanel final : public QFrame {
public:
    PopoverPanel(Popover* owner, QWidget* host, QWidget* content)
        : QFrame(host), owner_(owner), content_(content), prior_(QApplication::focusWidget()) {
        finn_objc_retain(reinterpret_cast<ObjcId>(owner_));
        setObjectName(QStringLiteral("finn_guest_popover"));
        setStyleSheet(QStringLiteral("QFrame#finn_guest_popover { background: palette(window); "
                                     "border: 1px solid palette(mid); border-radius: 7px; }"));
        content->setParent(this);
        content->move(3, 3);
        resize(content->size() + QSize(6, 6));
        content->show();
        qApp->installEventFilter(this);
    }
    ~PopoverPanel() override {
        if (owner_->panel == this) owner_->panel = nullptr;
        finn_objc_release(reinterpret_cast<ObjcId>(owner_));
    }
    void present(const QPoint& origin) {
        move(origin);
        show();
        raise();
        for (auto* child : findChildren<QWidget*>()) {
            if (!child->isVisible() || !child->isEnabled() || !(child->focusPolicy() & Qt::TabFocus)) continue;
            child->setFocus(Qt::PopupFocusReason);
            if (auto* date = qobject_cast<QDateEdit*>(child))
                date->setSelectedSection(date->currentSection());
            break;
        }
    }
    void dismiss() {
        if (owner_->panel != this) return;
        owner_->panel = nullptr;
        qApp->removeEventFilter(this);
        hide();
        if (content_) {
            content_->hide();
            content_->setParent(parentWidget());
        }
        if (prior_ && prior_->isVisible() && prior_->window() == window())
            prior_->setFocus(Qt::PopupFocusReason);
        // Closing from a guest button action must keep its controller
        // alive through the rest of the current dispatch.
        deleteLater();
    }

protected:
    bool eventFilter(QObject* watched, QEvent* event) override {
        if (owner_->panel != this) return false;
        const auto type = event->type();
        if ((type == QEvent::Hide && watched == parentWidget()) ||
            (type == QEvent::WindowDeactivate && watched == window() && owner_->behavior == 1)) {
            dismiss();
            return false;
        }
        if (type != QEvent::KeyPress && type != QEvent::MouseButtonPress) return false;
        auto* widget = qobject_cast<QWidget*>(watched);
        if (!widget) return false;
        const bool inside = widget == this || isAncestorOf(widget);
        if (type == QEvent::MouseButtonPress) {
            if (!inside && owner_->behavior != 0) {
                dismiss();
                return true;
            }
            return false;
        }
        if (widget->window() != window()) return false;
        auto* key = static_cast<QKeyEvent*>(event);
        if (key->key() == Qt::Key_Escape) {
            dismiss();
            return true;
        }
        if (inside && (key->key() == Qt::Key_Return || key->key() == Qt::Key_Enter)) {
            for (auto* button : findChildren<QPushButton*>()) {
                if (!button->isDefault() || !button->isEnabled() || !button->isVisible()) continue;
                button->click();
                return true;
            }
        }
        return false;
    }
private:
    Popover* owner_;
    QPointer<QWidget> content_, prior_;
};
#endif

void popover_dtor(ObjcId self) {
    auto* pop = reinterpret_cast<Popover*>(self);
    finn_objc_release(pop->controller);
    finn_objc_release(pop->appearance);
}
void popover_close(ObjcId self, ObjcSel) {
#ifdef FINN_DARWIN_QT6
    if (auto* panel = reinterpret_cast<Popover*>(self)->panel) panel->dismiss();
#else
    (void)self;
#endif
}
signed char popover_shown(ObjcId self, ObjcSel) {
#ifdef FINN_DARWIN_QT6
    return reinterpret_cast<Popover*>(self)->panel != nullptr;
#else
    (void)self;
    return 0;
#endif
}
void popover_set_controller(ObjcId self, ObjcSel, ObjcId value) {
    if (value && !finn_objc_isKindOfClass(value, g_cls_nsviewcontroller)) return;
    auto* pop = reinterpret_cast<Popover*>(self);
    if (value != pop->controller) popover_close(self, nullptr);
    nsview_set_owned_id(&pop->controller, value);
}
void popover_show(ObjcId self, ObjcSel, DarwinRect rect, ObjcId relative, std::uintptr_t edge) {
#ifdef FINN_DARWIN_QT6
    auto* pop = reinterpret_cast<Popover*>(self);
    if (!pop->controller || !finn_objc_isKindOfClass(relative, g_cls_nsview)) return;
    auto* anchor = reinterpret_cast<NSViewObj*>(relative)->widget;
    auto* window = qobject_cast<QMainWindow*>(anchor ? anchor->window() : nullptr);
    if (!window || !window->centralWidget()) return;
    auto* host = window->centralWidget();
    auto view = objc_send_name<ObjcId>(pop->controller, "view");
    if (!finn_objc_isKindOfClass(view, g_cls_nsview)) return;
    auto* root = reinterpret_cast<NSViewObj*>(view);
    if (!root->widget || root->widget == anchor || root->widget->isAncestorOf(anchor)) return;
    popover_close(self, nullptr);
    solve_view_tree(view, {});
    auto* content = root->widget;
    if (content->width() < 1 || content->height() < 1 ||
        content->width() + 6 > host->width() || content->height() + 6 > host->height()) {
        std::fprintf(stderr, "finn-darwin: popover content (%d x %d) does not fit the guest window\n",
                     content->width(), content->height());
        return;
    }
    auto* panel = new PopoverPanel(pop, host, content);
    pop->panel = panel;
    const auto pos = anchor->mapTo(host, QPoint(0, 0));
    const bool flipped = view_flipped(relative);
    const int left = pos.x() + qRound(rect.origin.x);
    const int top = pos.y() + (flipped ? qRound(rect.origin.y) :
        anchor->height() - qRound(rect.origin.y + rect.size.height));
    const int right = left + qRound(rect.size.width);
    const int bottom = top + qRound(rect.size.height);
    int x = (left + right - panel->width()) / 2;
    int y = (top + bottom - panel->height()) / 2;
    if (edge == 0 || edge == 2) x = edge == 0 ? left - panel->width() : right;
    else y = (edge == 1) != flipped ? bottom : top - panel->height();
    const int min_y = std::min(host->height() - panel->height(),
                               40);
    panel->present({std::clamp(x, 0, host->width() - panel->width()),
                    std::clamp(y, min_y, host->height() - panel->height())});
#else
    (void)self; (void)rect; (void)relative; (void)edge;
    std::fprintf(stderr, "finn-darwin: popover requires a Qt display\n");
#endif
}

void register_input_panels(ObjcClass* nsobj) {
    auto* picker = finn_objc_allocateClassPair(g_cls_nscontrol, "NSDatePicker", sizeof(DateField));
    picker->cpp_destructor = &datefield_dtor;
    auto bind = [](ObjcClass* cls, const char* selector, auto method) {
        finn_class_addMethod(cls, finn_sel_registerName(selector), to_imp(method));
    };
    bind(picker, "initWithFrame:", &datefield_init);
    bind(picker, "dateValue", &datefield_value);
    bind(picker, "setDateValue:", &datefield_set_value);
    bind(picker, "setLocale:", &datefield_set_locale);
    bind(picker, "setDatePickerStyle:", &datefield_set_style);
    bind(picker, "setDatePickerElements:", &datefield_set_elements);
    bind(picker, "setBezeled:", &datefield_set_frame);
    bind(picker, "setBordered:", &datefield_set_frame);
    bind(picker, "setDrawsBackground:", &nsview_setDrawsBackground);
    bind(picker, "drawsBackground", &nsview_drawsBackground);
    bind(picker, "datePickerStyle", +[](ObjcId s, ObjcSel) { return reinterpret_cast<DateField*>(s)->style; });
    bind(picker, "datePickerElements", +[](ObjcId s, ObjcSel) { return reinterpret_cast<DateField*>(s)->elements; });
    bind(picker, "locale", +[](ObjcId s, ObjcSel) { return reinterpret_cast<DateField*>(s)->locale; });
    finn_objc_registerClassPair(picker);

    auto* popover = finn_objc_allocateClassPair(nsobj, "NSPopover", sizeof(Popover));
    popover->cpp_destructor = &popover_dtor;
    bind(popover, "showRelativeToRect:ofView:preferredEdge:", &popover_show);
    bind(popover, "close", &popover_close);
    bind(popover, "performClose:", +[](ObjcId s, ObjcSel sel, ObjcId) { popover_close(s, sel); });
    bind(popover, "isShown", &popover_shown);
    bind(popover, "setContentViewController:", &popover_set_controller);
    bind(popover, "contentViewController", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Popover*>(s)->controller; });
    bind(popover, "setBehavior:", +[](ObjcId s, ObjcSel, std::intptr_t v) { reinterpret_cast<Popover*>(s)->behavior = v; });
    bind(popover, "behavior", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Popover*>(s)->behavior; });
    bind(popover, "setAppearance:", +[](ObjcId s, ObjcSel, ObjcId v) {
        nsview_set_owned_id(&reinterpret_cast<Popover*>(s)->appearance, v);
    });
    bind(popover, "appearance", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Popover*>(s)->appearance; });
    bind(popover, "setHasFullSizeContent:", +[](ObjcId s, ObjcSel, signed char v) { reinterpret_cast<Popover*>(s)->full_size = v; });
    bind(popover, "hasFullSizeContent", +[](ObjcId s, ObjcSel) -> signed char { return reinterpret_cast<Popover*>(s)->full_size; });
    bind(popover, "setAnimates:", +[](ObjcId s, ObjcSel, signed char v) { reinterpret_cast<Popover*>(s)->animates = v; });
    bind(popover, "animates", +[](ObjcId s, ObjcSel) -> signed char { return reinterpret_cast<Popover*>(s)->animates; });
    finn_objc_registerClassPair(popover);
}

void nsview_setAutoresizingMask(ObjcId self, ObjcSel, std::uint64_t mask) {
    reinterpret_cast<NSViewObj*>(self)->autoresizing_mask = mask;
}
std::uint64_t nsview_autoresizingMask(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->autoresizing_mask;
}
ObjcId nsbutton_cell(ObjcId self, ObjcSel) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    if (!v->cell) {
        ObjcClass* cell_cls = finn_objc_getClass("NSCell");
        if (!cell_cls) return nullptr;
        v->cell = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cell_cls), "alloc");
        if (v->cell) {
            v->cell = objc_send_name<ObjcId>(v->cell, "init");
        }
    }
    return v->cell;
}
signed char nsbutton_sendActionOn(ObjcId self, ObjcSel, std::uint64_t mask) {
    reinterpret_cast<NSViewObj*>(self)->send_action_on_mask = mask;
    return (mask & 0x2ull) ? 1 : 0;  // NSLeftMouseDownMask bit: integrate into click chain
}
void nsbutton_setImagePosition(ObjcId self, ObjcSel, std::int64_t position) {
    auto* v = reinterpret_cast<NSViewObj*>(self);
    v->image_position = position;
#ifdef FINN_DARWIN_QT6
    if (auto* checkbox = dynamic_cast<GuestCheckBox*>(v->widget)) {
        checkbox->position = int(position);
        checkbox->updateGeometry();
        checkbox->update();
    }
#endif
}
std::int64_t nsbutton_imagePosition(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->image_position;
}
void nsbutton_setAccessibilityTitle(ObjcId self, ObjcSel, ObjcId title) {
    nsview_set_owned_string(&reinterpret_cast<NSViewObj*>(self)->accessibility_title, title);
}
ObjcId nsbutton_accessibilityTitle(ObjcId self, ObjcSel) {
    return nsview_string_field(self, &NSViewObj::accessibility_title);
}

// --- NSWindow remaining storage setters ---
void nswindow_setHasShadow(ObjcId self, ObjcSel, signed char shadow) {
    reinterpret_cast<NSWindowObj*>(self)->has_shadow = shadow != 0;
}
signed char nswindow_hasShadow(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->has_shadow ? 1 : 0;
}
void nswindow_setIgnoresMouseEvents(ObjcId self, ObjcSel, signed char ignore) {
    reinterpret_cast<NSWindowObj*>(self)->ignores_mouse_events = ignore != 0;
}
signed char nswindow_ignoresMouseEvents(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->ignores_mouse_events ? 1 : 0;
}
void nswindow_setReleasedWhenClosed(ObjcId self, ObjcSel, signed char released) {
    reinterpret_cast<NSWindowObj*>(self)->released_when_closed = released != 0;
}
signed char nswindow_releasedWhenClosed(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->released_when_closed ? 1 : 0;
}
void nswindow_setAccessibilityElement(ObjcId self, ObjcSel, signed char element) {
    reinterpret_cast<NSWindowObj*>(self)->accessibility_element = element != 0;
}
signed char nswindow_accessibilityElement(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSWindowObj*>(self)->accessibility_element ? 1 : 0;
}

// EKAuthorizationStatusDenied (2): there is no event store to grant.
std::int64_t ek_authorizationStatusForEntityType(ObjcId, ObjcSel, std::int64_t) {
    return 2;
}

struct NSAnimationContextObj {
    ObjcObject base;
    double duration;
    ObjcId timing_function;
    std::int64_t grouping_behavior;
    bool allows_implicit_animation;
};

ObjcClass* g_cls_nsanimationcontext = nullptr;
thread_local ObjcId g_current_animation_context = nullptr;

ObjcId nsanimationcontext_currentContext(ObjcId, ObjcSel) {
    ObjcId result = g_current_animation_context;
    if (!result && g_cls_nsanimationcontext) {
        ObjcId ctx = finn_objc_alloc_object(g_cls_nsanimationcontext,
                                            sizeof(NSAnimationContextObj));
        if (ctx) {
            auto* c = reinterpret_cast<NSAnimationContextObj*>(ctx);
            c->duration = 0.0;
            c->grouping_behavior = 0;
            c->allows_implicit_animation = false;
            g_current_animation_context = ctx;
            result = ctx;
        }
    }
    if (std::getenv("FINN_DARWIN_MSGDEBUG")) {
        std::fprintf(stderr, "finn-darwin[msg-debug]: +currentContext -> %p\n", (void*)result);
    }
    return result;
}
void nsanimationcontext_setDuration(ObjcId self, ObjcSel, double duration) {
    reinterpret_cast<NSAnimationContextObj*>(self)->duration = duration;
}
double nsanimationcontext_duration(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSAnimationContextObj*>(self)->duration;
}
void nsanimationcontext_setTimingFunction(ObjcId self, ObjcSel, ObjcId function) {
    auto* c = reinterpret_cast<NSAnimationContextObj*>(self);
    if (c->timing_function != function) {
        finn_objc_retain(function);
        finn_objc_release(c->timing_function);
        c->timing_function = function;
    }
}
ObjcId nsanimationcontext_timingFunction(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSAnimationContextObj*>(self)->timing_function;
}
void nsanimationcontext_setGroupingBehavior(ObjcId self, ObjcSel, std::int64_t behavior) {
    reinterpret_cast<NSAnimationContextObj*>(self)->grouping_behavior = behavior;
}
std::int64_t nsanimationcontext_groupingBehavior(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSAnimationContextObj*>(self)->grouping_behavior;
}
void nsanimationcontext_setAllowsImplicitAnimation(ObjcId self, ObjcSel, signed char allow) {
    reinterpret_cast<NSAnimationContextObj*>(self)->allows_implicit_animation = allow != 0;
}
signed char nsanimationcontext_allowsImplicitAnimation(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSAnimationContextObj*>(self)->allows_implicit_animation ? 1 : 0;
}

// --- NSAnimationContext: run the groups now (no animation clock here) -----
void nsanimationcontext_runAnimationGroup(ObjcId, ObjcSel, ObjcId animations,
                                          ObjcId completion) {
    if (const char* skip = std::getenv("FINN_DARWIN_NO_ANIMATION_BLOCKS"); skip &&
        std::string(skip) == "1") {
        return;
    }
    // The changes block receives the group's context. Completion has no
    // parameters and sees the enclosing context again, including when nested.
    auto* previous = g_current_animation_context;
    auto* context = finn_objc_alloc_object(g_cls_nsanimationcontext, sizeof(NSAnimationContextObj));
    if (!context) return;
    g_current_animation_context = context;
    if (auto* group = reinterpret_cast<DarwinBlockLayout*>(animations); group && group->invoke) {
        using Changes = void (*)(void*, ObjcId);
        Changes invoke;
        std::memcpy(&invoke, &group->invoke, sizeof(invoke));
        invoke(group, context);
    }
    g_current_animation_context = previous;
    finn_objc_release(context);
    if (auto* done = reinterpret_cast<DarwinBlockLayout*>(completion); done && done->invoke) {
        using Completion = void (*)(void*);
        Completion invoke;
        std::memcpy(&invoke, &done->invoke, sizeof(invoke));
        invoke(done);
    }
}

void nsanimationcontext_group(ObjcId self, ObjcSel sel, ObjcId changes) {
    nsanimationcontext_runAnimationGroup(self, sel, changes, nullptr);
}

void nsanimationcontext_dtor(ObjcId obj) {
    finn_objc_release(reinterpret_cast<NSAnimationContextObj*>(obj)->timing_function);
}

ObjcId immediate_animator(ObjcId self, ObjcSel) { return self; }

// --- NSView anchors / autoresizing / display / geometry conversions --------
ObjcClass* g_cls_nslayoutanchor = nullptr;

ObjcId nslayoutanchor_for(ObjcId owner, std::int64_t attribute) {
    if (!g_cls_nslayoutanchor || !owner) return nullptr;
    ObjcId anchor = finn_objc_alloc_object(g_cls_nslayoutanchor,
                                           sizeof(NSLayoutAnchorObj));
    if (!anchor) return nullptr;
    auto* a = reinterpret_cast<NSLayoutAnchorObj*>(anchor);
    compat_weak_store(&a->owner, owner);
    a->attribute = attribute;
    return finn_objc_autorelease(anchor);
}
#define FINN_NS_ANCHOR_GETTER(fn_name, attr_value) \
    ObjcId fn_name(ObjcId self, ObjcSel) { return nslayoutanchor_for(self, attr_value); }
FINN_NS_ANCHOR_GETTER(nsview_topAnchor, layout::top)
FINN_NS_ANCHOR_GETTER(nsview_leftAnchor, layout::left)
FINN_NS_ANCHOR_GETTER(nsview_bottomAnchor, layout::bottom)
FINN_NS_ANCHOR_GETTER(nsview_rightAnchor, layout::right)
FINN_NS_ANCHOR_GETTER(nsview_leadingAnchor, layout::leading)
FINN_NS_ANCHOR_GETTER(nsview_trailingAnchor, layout::trailing)
FINN_NS_ANCHOR_GETTER(nsview_widthAnchor, layout::width)
FINN_NS_ANCHOR_GETTER(nsview_heightAnchor, layout::height)
FINN_NS_ANCHOR_GETTER(nsview_centerXAnchor, layout::centerX)
FINN_NS_ANCHOR_GETTER(nsview_centerYAnchor, layout::centerY)
#undef FINN_NS_ANCHOR_GETTER
void nslayoutanchor_dtor(ObjcId obj) {
    auto* a = reinterpret_cast<NSLayoutAnchorObj*>(obj);
    compat_weak_store(&a->owner, nullptr);
}
ObjcId nslayoutanchor_constraint_common(ObjcId self, ObjcSel, ObjcId other, double constant,
                                        std::int64_t relation) {
    auto* a = reinterpret_cast<NSLayoutAnchorObj*>(self);
    ObjcId other_item = nullptr;
    std::int64_t other_attr = 0;
    if (other) {
        auto* o = reinterpret_cast<NSLayoutAnchorObj*>(other);
        other_item = o->owner;
        other_attr = o->attribute;
    }
    return nslayoutconstraint_constraintWithItem(nullptr, nullptr, a->owner,
                                                 a->attribute, relation, other_item,
                                                 other_attr, 1.0, constant);
}
ObjcId nslayoutanchor_equalToConstant(ObjcId self, ObjcSel sel, double value) {
    return nslayoutanchor_constraint_common(self, sel, nullptr, value, 0);
}
ObjcId nslayoutanchor_minimum(ObjcId self, ObjcSel sel, double value) {
    return nslayoutanchor_constraint_common(self, sel, nullptr, value, 1);
}
ObjcId nslayoutanchor_maximum(ObjcId self, ObjcSel sel, double value) {
    return nslayoutanchor_constraint_common(self, sel, nullptr, value, -1);
}
ObjcId nslayoutanchor_constraintEqual(ObjcId self, ObjcSel sel, ObjcId other) {
    return nslayoutanchor_constraint_common(self, sel, other, 0.0, 0);
}
ObjcId nslayoutanchor_constraintEqualConstant(ObjcId self, ObjcSel sel, ObjcId other,
                                              double constant) {
    (void)sel;
    return nslayoutanchor_constraint_common(self, nullptr, other, constant, 0);
}
ObjcId nslayoutanchor_constraintLess(ObjcId self, ObjcSel sel, ObjcId other, double constant) {
    (void)sel;
    return nslayoutanchor_constraint_common(self, nullptr, other, constant, -1);
}
ObjcId nslayoutanchor_constraintGreater(ObjcId self, ObjcSel sel, ObjcId other, double constant) {
    (void)sel;
    return nslayoutanchor_constraint_common(self, nullptr, other, constant, 1);
}

void nsview_setTranslatesAutoresizingMaskIntoConstraints(ObjcId self, ObjcSel, signed char on) {
    reinterpret_cast<NSViewObj*>(self)->translates_autoresizing = on != 0;
}
signed char nsview_translatesAutoresizingMaskIntoConstraints(ObjcId self, ObjcSel) {
    return reinterpret_cast<NSViewObj*>(self)->translates_autoresizing ? 1 : 0;
}
void nsview_setNeedsDisplay(ObjcId self, ObjcSel, signed char dirty) {
#ifdef FINN_DARWIN_QT6
    if (auto* widget = reinterpret_cast<NSViewObj*>(self)->widget; widget && dirty)
        widget->update();
#else
    (void)self; (void)dirty;
#endif
}
void nsview_setNeedsDisplayInRect(ObjcId self, ObjcSel, DarwinRect) {
    nsview_setNeedsDisplay(self, nullptr, 1);
}

DarwinPoint nsview_convertPointFromView(ObjcId self, ObjcSel, DarwinPoint point, ObjcId other) {
    return convert_point(point, other, self);
}
DarwinPoint nsview_convertPointToView(ObjcId self, ObjcSel, DarwinPoint point, ObjcId other) {
    return convert_point(point, self, other);
}
DarwinRect convert_rect(DarwinRect r, ObjcId source, ObjcId target) {
    const auto p = convert_point(r.origin, source, target);
    const auto q = convert_point({r.origin.x, r.origin.y + r.size.height}, source, target);
    return {{p.x, std::min(p.y, q.y)}, r.size};
}
DarwinRect nsview_convertRectFromView(ObjcId self, ObjcSel, DarwinRect rect, ObjcId other) {
    return convert_rect(rect, other, self);
}
DarwinRect nsview_convertRectToView(ObjcId self, ObjcSel, DarwinRect rect, ObjcId other) {
    return convert_rect(rect, self, other);
}

// --- EKEventStore (honestly empty: there is no calendar store here) -------
void ek_invoke_completion(ObjcId block, bool granted) {
    if (!block) return;
    if (std::getenv("FINN_DARWIN_STATUS_DEBUG")) {
        std::fprintf(stderr, "finn-darwin[status-debug]: EK completion granted=%d\n",
                     granted ? 1 : 0);
    }
    ObjcId error = nullptr;
    if (!granted) {
        ObjcClass* err_cls = finn_objc_getClass("NSError");
        if (err_cls) {
            ObjcId err = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(err_cls), "alloc");
            error = objc_send_name<ObjcId>(err, "initWithDomain:code:userInfo:",
                                           nsstring_from_utf8("EKErrorDomain"), 1, nullptr);
        }
    }
    auto* layout = reinterpret_cast<DarwinBlockLayout*>(block);
    if (layout && layout->invoke) {
        using CompletionFn = void (*)(void*, bool, ObjcId);
        reinterpret_cast<CompletionFn>(layout->invoke)(block, granted, error);
    }
}
ObjcId ek_requestFullAccess(ObjcId, ObjcSel, ObjcId completion) {
    // FINN_DARWIN_EK_GRANT=1 simulates the user granting calendar access
    // (diagnostic aid; the store itself stays honestly empty).
    ek_invoke_completion(completion, std::getenv("FINN_DARWIN_EK_GRANT") != nullptr);
    return nullptr;
}
ObjcId ek_requestAccess(ObjcId, ObjcSel, std::int64_t, ObjcId completion) {
    ek_invoke_completion(completion, std::getenv("FINN_DARWIN_EK_GRANT") != nullptr);
    return nullptr;
}
ObjcId ek_empty_array(ObjcId, ObjcSel) {
    return objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "array");
}
ObjcId ek_eventsMatchingPredicate(ObjcId self, ObjcSel sel, ObjcId) {
    return ek_empty_array(self, sel);
}
ObjcId ek_calendars(ObjcId self, ObjcSel sel) { return ek_empty_array(self, sel); }
ObjcId ek_eventWithIdentifier(ObjcId, ObjcSel, ObjcId) { return nullptr; }
ObjcId ek_store_init(ObjcId self, ObjcSel) { return self; }
signed char ek_store_reset(ObjcId, ObjcSel) { return 1; }
ObjcId ek_calendars_for_entity_type(ObjcId self, ObjcSel sel, std::int64_t) {
    return ek_empty_array(self, sel);
}

// NSPredicate carrying an EventKit fetch window.  The store has no
// calendars behind it, so eventsMatchingPredicate: stays empty; the
// predicate itself faithfully retains its start/end/calendars.
struct EKPredicateObj {
    ObjcObject base;
    ObjcId start_date;
    ObjcId end_date;
    ObjcId calendars;
};

ObjcClass* g_cls_nspredicate = nullptr;

void ek_predicate_dtor(ObjcId obj) {
    auto* p = reinterpret_cast<EKPredicateObj*>(obj);
    finn_objc_release(p->start_date);
    finn_objc_release(p->end_date);
    finn_objc_release(p->calendars);
    p->start_date = p->end_date = p->calendars = nullptr;
}

ObjcId ek_predicate_for_events(ObjcId, ObjcSel, ObjcId start, ObjcId end, ObjcId calendars) {
    if (!g_cls_nspredicate) return nullptr;
    auto* p = reinterpret_cast<EKPredicateObj*>(
        finn_objc_alloc_object(g_cls_nspredicate, sizeof(EKPredicateObj)));
    if (!p) return nullptr;
    p->start_date = finn_objc_retain(start);
    p->end_date = finn_objc_retain(end);
    p->calendars = finn_objc_retain(calendars);
    return reinterpret_cast<ObjcId>(p);
}

// --- NSOpenPanel & NSSavePanel -> QFileDialog ---
ObjcId nssavepanel_create(ObjcClass* cls) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(
        finn_objc_alloc_object(cls, sizeof(NSSavePanelObj)));
    p->title = new std::string();
    p->default_name = new std::string();
    p->directory = new std::string();
    p->selected_path = new std::string();
    p->can_choose_files = true;
    p->can_choose_dirs = false;
    p->allows_multiple = false;
    return reinterpret_cast<ObjcId>(p);
}

ObjcId nssavepanel_savePanel(ObjcId, ObjcSel) {
    return nssavepanel_create(g_cls_nssavepanel);
}
ObjcId nsopenpanel_openPanel(ObjcId, ObjcSel) {
    return nssavepanel_create(g_cls_nsopenpanel);
}
void nssavepanel_setTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(self);
    if (!p->title) p->title = new std::string();
    *p->title = nsstring_to_utf8(title);
}
void nssavepanel_setNameField(ObjcId self, ObjcSel, ObjcId name) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(self);
    if (!p->default_name) p->default_name = new std::string();
    *p->default_name = nsstring_to_utf8(name);
}
void nssavepanel_setDirURL(ObjcId self, ObjcSel, ObjcId url) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(self);
    if (!p->directory) p->directory = new std::string();
    ObjcId path_obj = url ? objc_send_name<ObjcId>(url, "path") : nullptr;
    *p->directory = nsstring_to_utf8(path_obj);
}
void nsopenpanel_setCanChooseFiles(ObjcId self, ObjcSel, signed char v) {
    reinterpret_cast<NSSavePanelObj*>(self)->can_choose_files = (v != 0);
}
void nsopenpanel_setCanChooseDirs(ObjcId self, ObjcSel, signed char v) {
    reinterpret_cast<NSSavePanelObj*>(self)->can_choose_dirs = (v != 0);
}
void nsopenpanel_setAllowsMultiple(ObjcId self, ObjcSel, signed char v) {
    reinterpret_cast<NSSavePanelObj*>(self)->allows_multiple = (v != 0);
}
ObjcId nssavepanel_URL(ObjcId self, ObjcSel) {
    auto* p = reinterpret_cast<const NSSavePanelObj*>(self);
    if (!p || !p->selected_path || p->selected_path->empty()) return nullptr;
    return finn_objc_autorelease(nsurl_from_path(*p->selected_path));
}
ObjcId nsopenpanel_URLs(ObjcId self, ObjcSel) {
    ObjcClass* arr_cls = finn_objc_getClass("NSMutableArray");
    ObjcId arr = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(arr_cls), "array");
    if (ObjcId u = nssavepanel_URL(self, nullptr)) {
        objc_send_name<void>(arr, "addObject:", u);
    }
    return finn_objc_autorelease(arr);
}

std::intptr_t nssavepanel_runModal(ObjcId self, ObjcSel) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(self);
    if (!p->selected_path) p->selected_path = new std::string();
    p->selected_path->clear();
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    const QString title = QString::fromStdString(p->title ? *p->title : "Save");
    std::string init_path = p->directory ? *p->directory : "";
    if (p->default_name && !p->default_name->empty()) {
        init_path = (fs::path(init_path) / *p->default_name).string();
    }
    const QString chosen = QFileDialog::getSaveFileName(
        nullptr, title, QString::fromStdString(init_path));
    if (chosen.isEmpty()) return 0;  // NSModalResponseCancel
    *p->selected_path = chosen.toStdString();
    return 1;  // NSModalResponseOK
#else
    std::fprintf(stderr, "finn-darwin: NSSavePanel runModal unavailable without Qt6 backend.\n");
    return 0;
#endif
}

std::intptr_t nsopenpanel_runModal(ObjcId self, ObjcSel) {
    auto* p = reinterpret_cast<NSSavePanelObj*>(self);
    if (!p->selected_path) p->selected_path = new std::string();
    p->selected_path->clear();
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    const QString title = QString::fromStdString(p->title ? *p->title : "Open");
    const QString dir = QString::fromStdString(p->directory ? *p->directory : "");
    QString chosen;
    if (p->can_choose_dirs && !p->can_choose_files) {
        chosen = QFileDialog::getExistingDirectory(nullptr, title, dir);
    } else {
        chosen = QFileDialog::getOpenFileName(nullptr, title, dir);
    }
    if (chosen.isEmpty()) return 0;
    *p->selected_path = chosen.toStdString();
    return 1;
#else
    std::fprintf(stderr, "finn-darwin: NSOpenPanel runModal unavailable without Qt6 backend.\n");
    return 0;
#endif
}

// --- NSPasteboard -> QClipboard ---
ObjcId nspasteboard_general(ObjcId, ObjcSel) {
    if (!g_general_pasteboard) {
        auto* pb = reinterpret_cast<NSPasteboardObj*>(
            finn_objc_alloc_object(g_cls_nspasteboard, sizeof(NSPasteboardObj)));
        pb->entries = new std::map<std::string, std::string>();
        pb->change_count = 0;
        g_general_pasteboard = reinterpret_cast<ObjcId>(pb);
    }
    return g_general_pasteboard;
}

std::intptr_t nspasteboard_clearContents(ObjcId self, ObjcSel) {
    auto* pb = reinterpret_cast<NSPasteboardObj*>(self);
    if (pb->entries) pb->entries->clear();
    ++pb->change_count;
#ifdef FINN_DARWIN_QT6
    if (QApplication* qa = ensure_qapp()) {
        if (QClipboard* cb = qa->clipboard()) cb->clear();
    }
#endif
    return pb->change_count;
}

signed char nspasteboard_setStringForType(ObjcId self, ObjcSel, ObjcId str, ObjcId type) {
    auto* pb = reinterpret_cast<NSPasteboardObj*>(self);
    if (!pb->entries) pb->entries = new std::map<std::string, std::string>();
    const std::string text = nsstring_to_utf8(str);
    const std::string key = type ? nsstring_to_utf8(type) : "public.utf8-plain-text";
    (*pb->entries)[key] = text;
    ++pb->change_count;
#ifdef FINN_DARWIN_QT6
    if (QApplication* qa = ensure_qapp()) {
        if (QClipboard* cb = qa->clipboard()) cb->setText(QString::fromStdString(text));
    }
#endif
    return 1;
}

ObjcId nspasteboard_stringForType(ObjcId self, ObjcSel, ObjcId type) {
    auto* pb = reinterpret_cast<NSPasteboardObj*>(self);
#ifdef FINN_DARWIN_QT6
    if (QApplication* qa = ensure_qapp()) {
        if (QClipboard* cb = qa->clipboard()) {
            const QString txt = cb->text();
            if (!txt.isEmpty()) return nsstring_from_utf8(txt.toStdString());
        }
    }
#endif
    if (!pb->entries) return nullptr;
    const std::string key = type ? nsstring_to_utf8(type) : "public.utf8-plain-text";
    if (auto it = pb->entries->find(key); it != pb->entries->end()) {
        return nsstring_from_utf8(it->second);
    }
    return nullptr;
}

// --- NSWorkspace -> finn-open ---
ObjcId nsworkspace_shared(ObjcId, ObjcSel) {
    if (!g_shared_workspace) {
        g_shared_workspace = finn_objc_alloc_object(g_cls_nsworkspace);
    }
    return g_shared_workspace;
}

signed char nsworkspace_openURL(ObjcId, ObjcSel, ObjcId url) {
    if (!url) return 0;
    ObjcId str_obj = objc_send_name<ObjcId>(url, "absoluteString");
    const std::string target = nsstring_to_utf8(str_obj);
    if (target.empty()) return 0;
    if (!finn::compat::executable_exists("finn-open")) {
        std::fprintf(stderr, "finn-darwin: NSWorkspace openURL requires finn-open in PATH.\n");
        return 0;
    }
    const pid_t pid = ::fork();
    if (pid < 0) return 0;
    if (pid == 0) {
        char prog[] = "finn-open";
        char* argv[] = {prog, const_cast<char*>(target.c_str()), nullptr};
        ::execvp(prog, argv);
        ::_exit(127);
    }
    return 1;
}

// --- NSImage ---
bool probe_image_size(const std::string& path, DarwinSize* out) {
    std::ifstream in(path, std::ios::binary);
    if (!in) return false;
    std::uint8_t hdr[24] = {};
    in.read(reinterpret_cast<char*>(hdr), sizeof(hdr));
    if (in.gcount() >= 24 &&
        hdr[0] == 0x89u && hdr[1] == 'P' && hdr[2] == 'N' && hdr[3] == 'G' &&
        hdr[12] == 'I' && hdr[13] == 'H' && hdr[14] == 'D' && hdr[15] == 'R') {
        const std::uint32_t w = (static_cast<std::uint32_t>(hdr[16]) << 24) |
                                (static_cast<std::uint32_t>(hdr[17]) << 16) |
                                (static_cast<std::uint32_t>(hdr[18]) << 8) | hdr[19];
        const std::uint32_t h = (static_cast<std::uint32_t>(hdr[20]) << 24) |
                                (static_cast<std::uint32_t>(hdr[21]) << 16) |
                                (static_cast<std::uint32_t>(hdr[22]) << 8) | hdr[23];
        out->width = static_cast<double>(w);
        out->height = static_cast<double>(h);
        return true;
    }
#ifdef FINN_DARWIN_QT6
    QPixmap pm(QString::fromStdString(path));
    if (!pm.isNull()) {
        out->width = static_cast<double>(pm.width());
        out->height = static_cast<double>(pm.height());
        return true;
    }
#endif
    return true;
}

ObjcId nsimage_initWithContentsOfFile(ObjcId self, ObjcSel, ObjcId path_obj) {
    const std::string path = nsstring_to_utf8(path_obj);
    std::error_code ec;
    if (path.empty() || !fs::is_regular_file(path, ec)) {
        finn_objc_release(self);
        return nullptr;
    }
    auto* img = reinterpret_cast<NSImageObj*>(self);
    delete img->path;
    img->path = new std::string(path);
    img->size = {0.0, 0.0};
    img->valid = probe_image_size(path, &img->size);
    return self;
}

ObjcId nsimage_copy(ObjcId self, ObjcSel) {
    // A copy can change template and accessibility attributes without
    // replacing the image registered under the original name.
    auto* src = reinterpret_cast<NSImageObj*>(self);
    auto obj = finn_objc_alloc_object(g_cls_nsimage);
    auto* dst = reinterpret_cast<NSImageObj*>(obj);
    dst->size = src->size;
    dst->valid = src->valid;
    dst->is_template = src->is_template;
    dst->path = src->path ? new std::string(*src->path) : nullptr;
    dst->bitmap = src->bitmap ? new CatalogImage(*src->bitmap) : nullptr;
    dst->description = finn_objc_retain(src->description);
    return obj;
}

ObjcId nsimage_initWithSize(ObjcId self, ObjcSel, DarwinSize sz) {
    auto* img = reinterpret_cast<NSImageObj*>(self);
    if (!img->path) img->path = new std::string();
    img->size = sz;
    img->valid = true;
    return self;
}

// A guest may request a named color from every cell's drawRect:. Keep
// just the active bundle's immutable catalog on the calling thread.
std::string_view main_asset_catalog() {
    static thread_local std::string loaded_root, bytes;
    const auto root = main_bundle_path();
    if (root.empty()) return {};
    if (root == loaded_root) return bytes;
    std::error_code ec;
    const auto path = fs::path(root) / "Contents" / "Resources" / "Assets.car";
    const auto length = fs::file_size(path, ec);
    if (ec || !length || length > 64 * 1024 * 1024 || !fs::is_regular_file(path, ec)) return {};
    std::ifstream input(path, std::ios::binary);
    std::string data(length, '\0');
    if (!input.read(data.data(), static_cast<std::streamsize>(length))) return {};
    loaded_root = root;
    bytes = std::move(data);
    return bytes;
}

#ifdef FINN_DARWIN_QT6
QColor resolved_color(const NSColorObj& color) {
    auto& theme = finn::ui::FinnThemeManager::instance();
    using Source = NSColorObj::Source;
    switch (color.source) {
        case Source::Label: {
            const double v = theme.isDark() ? 1.0 : 0.0;
            return QColor::fromRgbF(v, v, v, color.a);
        }
        case Source::Accent: return theme.tokens().accent;
        case Source::Window: return theme.tokens().bone;
        case Source::SubtleFill: return theme.tokens().hair;
        case Source::Asset:
            if (auto c = catalog_color(main_asset_catalog(), *color.name, theme.isDark()))
                return QColor::fromRgbF(c->red, c->green, c->blue, c->alpha);
            break;
        case Source::Fixed: break;
    }
    return QColor::fromRgbF(color.r, color.g, color.b, color.a);
}
void refresh_view_theme(ObjcId root) {
    if (!root) return;
    auto* view = reinterpret_cast<NSViewObj*>(root);
    if (view->text_color) nstextfield_setTextColor(root, nullptr, view->text_color);
    if (view->image || view->alternate_image) update_button_image(view);
    if (finn_objc_isKindOfClass(root, finn_objc_getClass("NSSegmentedControl"))) refresh_segments(root);
    if (view->widget) view->widget->update();
    if (view->subviews)
        for (auto child : *view->subviews) refresh_view_theme(child);
}
#endif

ObjcId nscolor_named(ObjcId self, ObjcSel sel, ObjcId key) {
    bool dark = false;
#ifdef FINN_DARWIN_QT6
    dark = finn::ui::FinnThemeManager::instance().isDark();
#endif
    const auto name = nsstring_to_utf8(key);
    auto color = catalog_color(main_asset_catalog(), name, dark);
    if (!color) return nullptr;
    auto result = nscolor_rgba(self, sel, color->red, color->green, color->blue, color->alpha);
    reinterpret_cast<NSColorObj*>(result)->name = new std::string(name);
    return finn_objc_autorelease(dynamic_color(result, NSColorObj::Source::Asset));
}

ObjcId nsimage_imageNamed(ObjcId, ObjcSel, ObjcId name_obj) {
    const std::string name = nsstring_to_utf8(name_obj);
    if (name.empty()) return nullptr;
    {
        std::lock_guard lock(named_image_lock);
        const auto it = named_images.find(name);
        if (it != named_images.end()) return finn_objc_autorelease(finn_objc_try_retain(it->second));
    }
    // An installed guest sees a virtual /Applications path. Resource IO
    // needs the bundle's actual directory on the host.
    const std::string root = main_bundle_path();
    std::error_code ec;
    if (!root.empty()) {
        const fs::path res = fs::path(root) / "Contents" / "Resources";
        const std::vector<fs::path> candidates = {
            res / name,
            res / (name + ".png"),
            res / (name + ".icns"),
        };
        for (const auto& c : candidates) {
            if (fs::is_regular_file(c, ec)) {
                ObjcId img = finn_objc_alloc_object(g_cls_nsimage, sizeof(NSImageObj));
                return nsimage_initWithContentsOfFile(img, nullptr, nsstring_from_utf8(c.string()));
            }
        }
        if (auto decoded = catalog_image(main_asset_catalog(), name)) {
            ObjcId obj = finn_objc_alloc_object(g_cls_nsimage, sizeof(NSImageObj));
            if (!obj) return nullptr;
            auto* img = reinterpret_cast<NSImageObj*>(obj);
            img->size = {decoded->width / decoded->scale, decoded->height / decoded->scale};
            img->valid = true;
            img->name = new std::string(name);
            img->is_template = decoded->is_template;
            img->bitmap = new CatalogImage(std::move(*decoded));
            return finn_objc_autorelease(obj);
        }
    }
    if (fs::is_regular_file(name, ec)) {
        ObjcId img = finn_objc_alloc_object(g_cls_nsimage, sizeof(NSImageObj));
        return nsimage_initWithContentsOfFile(img, nullptr, name_obj);
    }
    std::fprintf(stderr, "finn-darwin: named image unavailable: %s\n", name.c_str());
    return nullptr;
}

DarwinSize nsimage_size(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSImageObj*>(self)->size;
}

void nsimage_drawInRect(ObjcId self, ObjcSel, DarwinRect dest) {
#ifdef FINN_DARWIN_QT6
    const auto [x, y] = dest.origin;
    const auto [w, h] = dest.size;
    if (!current_painter || !std::isfinite(x) || !std::isfinite(y) ||
        !(w > 0 && h > 0 && w <= 1e6 && h <= 1e6)) return;
    const auto* img = reinterpret_cast<NSImageObj*>(self);
    QImage pixels;
    if (img->bitmap) pixels = image_pixels(*img, Qt::black);
    else if (img->path && !img->path->empty()) pixels.load(QString::fromStdString(*img->path));
    if (pixels.isNull()) return;
    auto& p = *current_painter;
    p.save();
    if (p.worldTransform().m22() < 0) {
        p.translate(0, y + y + h);
        p.scale(1, -1);
    }
    p.setRenderHint(QPainter::SmoothPixmapTransform);
    p.drawImage(QRectF(x, y, w, h), pixels);
    p.restore();
#else
    (void)self; (void)dest;
#endif
}

void nsimage_setSize(ObjcId self, ObjcSel, DarwinSize sz) {
    reinterpret_cast<NSImageObj*>(self)->size = sz;
}

signed char nsimage_isValid(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSImageObj*>(self)->valid ? 1 : 0;
}

// --- NSTimer -> QTimer ---
double timer_now_epoch() {
    return std::chrono::duration<double>(
               std::chrono::system_clock::now().time_since_epoch())
        .count();
}

void nstimer_fill(ObjcId self, double interval, ObjcId target, ObjcSel sel, ObjcId user_info,
                  signed char repeats, double fire_date_epoch) {
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    if (!t) return;
    t->interval = std::isfinite(interval) ? std::max(0.0, interval) : 0.0;
    if (t->target != target) {
        finn_objc_release(t->target);
        t->target = finn_objc_retain(target);
    }
    t->selector = sel;
    if (t->user_info != user_info) {
        finn_objc_release(t->user_info);
        t->user_info = finn_objc_retain(user_info);
    }
    t->repeats = (repeats != 0);
    t->fire_date = std::isfinite(fire_date_epoch) ? fire_date_epoch : timer_now_epoch();
    t->valid = true;
    t->scheduled = false;
}

void nstimer_invalidate(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    if (!t->valid) return;
    t->valid = false;
    const bool scheduled = t->scheduled;
    t->scheduled = false;
#ifdef FINN_DARWIN_QT6
    if (t->qtimer) t->qtimer->stop();
#endif
    auto target = t->target;
    t->target = nullptr;
    finn_objc_release(target);
    if (scheduled) finn_objc_release(self);
}

void nstimer_fire(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    if (!t->valid) return;
    // A callback can invalidate its timer and drop both owners during dispatch.
    finn_objc_retain(self);
    auto target = finn_objc_retain(t->target);
    if (target && t->selector) objc_send<void>(target, t->selector, self);
    if (!t->repeats) nstimer_invalidate(self, nullptr);
    finn_objc_release(target);
    finn_objc_release(self);
}

#ifdef FINN_DARWIN_QT6
void nstimer_arm(NSTimerObj* timer) {
    const double ms = std::ceil((timer->fire_date - timer_now_epoch()) * 1000.0);
    timer->qtimer->start(static_cast<int>(std::clamp(ms, 1.0, double(std::numeric_limits<int>::max()))));
}

void nstimer_timeout(ObjcId self) {
    auto* timer = reinterpret_cast<NSTimerObj*>(self);
    if (!timer->valid) return;
    // QTimer's maximum interval is shorter than a distant Cocoa deadline.
    if (timer->fire_date > timer_now_epoch()) {
        nstimer_arm(timer);
        return;
    }
    finn_objc_retain(self);
    auto* pool = finn_objc_autoreleasePoolPush();
    nstimer_fire(self, nullptr);
    if (timer->valid && timer->repeats && !timer->qtimer->isActive()) {
        // Preserve the original cadence across late callbacks. An explicit
        // setFireDate: in the callback has already rearmed the timer.
        const double now = timer_now_epoch();
        const double period = std::max(0.0001, timer->interval);
        const double elapsed = std::max(0.0, now - timer->fire_date);
        timer->fire_date += (std::floor(elapsed / period) + 1) * period;
        nstimer_arm(timer);
    }
    finn_objc_autoreleasePoolPop(pool);
    finn_objc_release(self);
}
#endif

void nstimer_schedule(ObjcId self) {
#ifdef FINN_DARWIN_QT6
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    if (!t || !t->valid || t->scheduled || !ensure_qapp()) return;
    t->scheduled = true;
    finn_objc_retain(self);  // The run loop owns a scheduled timer until invalidation.
    t->qtimer = new QTimer();
    t->qtimer->setSingleShot(true);
    t->qtimer->setTimerType(Qt::PreciseTimer);
    QObject::connect(t->qtimer, &QTimer::timeout, [self] { nstimer_timeout(self); });
    nstimer_arm(t);
#else
    (void)self;
#endif
}

ObjcId nstimer_scheduledTimer(ObjcId, ObjcSel, double interval, ObjcId target, ObjcSel sel,
                              ObjcId user_info, signed char repeats) {
    auto* t = reinterpret_cast<NSTimerObj*>(
        finn_objc_alloc_object(g_cls_nstimer, sizeof(NSTimerObj)));
    ObjcId self = reinterpret_cast<ObjcId>(t);
    nstimer_fill(self, interval, target, sel, user_info, repeats,
                 timer_now_epoch() + std::max(0.0, interval));
    nstimer_schedule(self);
    return finn_objc_autorelease(self);
}

// Unscheduled timers: configured here, started by -[NSRunLoop addTimer:forMode:].
ObjcId nstimer_init_with_time_interval(ObjcId self, ObjcSel, double interval, ObjcId target,
                                       ObjcSel sel, ObjcId user_info, signed char repeats) {
    nstimer_fill(self, interval, target, sel, user_info, repeats,
                 timer_now_epoch() + std::max(0.0, interval));
    return self;
}

ObjcId nstimer_init_with_fire_date(ObjcId self, ObjcSel, ObjcId fire_date, double interval,
                                   ObjcId target, ObjcSel sel, ObjcId user_info,
                                   signed char repeats) {
    double epoch = timer_now_epoch() + std::max(0.0, interval);
    if (fire_date) {
        epoch = objc_send_name<double>(fire_date, "timeIntervalSince1970");
    }
    nstimer_fill(self, interval, target, sel, user_info, repeats, epoch);
    return self;
}

signed char nstimer_isValid(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSTimerObj*>(self)->valid ? 1 : 0;
}

ObjcId nstimer_fireDate(ObjcId self, ObjcSel) {
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    auto date = reinterpret_cast<ObjcId>(finn_objc_getClass("NSDate"));
    return finn_objc_autorelease(objc_send_name<ObjcId>(date, "dateWithTimeIntervalSince1970:", t->fire_date));
}

void nstimer_setFireDate(ObjcId self, ObjcSel, ObjcId date) {
    auto* t = reinterpret_cast<NSTimerObj*>(self);
    if (!t->valid || !finn_objc_isKindOfClass(date, finn_objc_getClass("NSDate"))) return;
    const double next = objc_send_name<double>(date, "timeIntervalSince1970");
    if (!std::isfinite(next)) return;
    t->fire_date = next;
#ifdef FINN_DARWIN_QT6
    if (t->scheduled) nstimer_arm(t);
#endif
}

ObjcId nstimer_userInfo(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSTimerObj*>(self)->user_info;
}

double nstimer_timeInterval(ObjcId self, ObjcSel) {
    return reinterpret_cast<const NSTimerObj*>(self)->interval;
}

// --- NSAlert / NSColor / NSFont ---
void nsalert_setMessageText(ObjcId self, ObjcSel, ObjcId txt) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    if (!a->message) a->message = new std::string();
    *a->message = nsstring_to_utf8(txt);
}
void nsalert_setInformativeText(ObjcId self, ObjcSel, ObjcId txt) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    if (!a->info) a->info = new std::string();
    *a->info = nsstring_to_utf8(txt);
}
ObjcId nsalert_messageText(ObjcId self, ObjcSel) {
    const auto* message = reinterpret_cast<NSAlertObj*>(self)->message;
    return finn_objc_autorelease(nsstring_from_utf8(message ? *message : ""));
}
ObjcId nsalert_informativeText(ObjcId self, ObjcSel) {
    const auto* info = reinterpret_cast<NSAlertObj*>(self)->info;
    return finn_objc_autorelease(nsstring_from_utf8(info ? *info : ""));
}
void nsalert_setIcon(ObjcId self, ObjcSel, ObjcId icon) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    if (icon != a->icon) {
        finn_objc_retain(icon);
        finn_objc_release(a->icon);
        a->icon = icon;
    }
}
void nsalert_setShowsHelp(ObjcId self, ObjcSel, bool value) {
    reinterpret_cast<NSAlertObj*>(self)->shows_help = value;
}
void nsalert_setDelegate(ObjcId self, ObjcSel, ObjcId delegate) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    if (delegate != a->delegate) {
        finn_objc_retain(delegate);
        finn_objc_release(a->delegate);
        a->delegate = delegate;
    }
}
ObjcId nsalert_addButtonWithTitle(ObjcId self, ObjcSel, ObjcId title) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    if (!a->buttons) a->buttons = new std::vector<ObjcId>();
    // The guest can change the title or disable this button before presentation.
    // QMessageBox owns the actual widgets during each presentation.
    ObjcId button = finn_objc_alloc_object(g_cls_nsbutton, sizeof(NSViewObj));
    init_view_defaults(reinterpret_cast<NSViewObj*>(button), {{0, 0}, {120, 32}});
    nsbutton_setTitle(button, nullptr, title);
    a->buttons->push_back(button);
    return button;
}

ObjcId nsalert_buttons(ObjcId self, ObjcSel) {
    const auto* buttons = reinterpret_cast<NSAlertObj*>(self)->buttons;
    auto cls = reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray"));
    return finn_objc_autorelease(objc_send_name<ObjcId>(cls, "arrayWithObjects:count:",
        buttons ? buttons->data() : nullptr, buttons ? buttons->size() : std::size_t{0}));
}

#ifdef FINN_DARWIN_QT6
void configure_alert(QMessageBox& box, const NSAlertObj& alert) {
    const auto bundle = main_bundle_path();
    if (!bundle.empty()) box.setWindowTitle(QString::fromStdString(fs::path(bundle).stem().string()));
    else if (auto* parent = box.parentWidget()) box.setWindowTitle(parent->windowTitle());
    // A short message still needs room for the window title and controls.
    box.setStyleSheet(QStringLiteral(
        "QMessageBox QLabel { min-width: 204px; }"
        "QMessageBox QPushButton { min-width: 56px; }"
        "QMessageBox QPushButton:focus { outline: none; border: 1px solid palette(highlight); }"
        "QMessageBox QPushButton:default:focus { border: 1px solid palette(highlighted-text); }"));
    box.setTextFormat(Qt::PlainText);
    if (alert.message) box.setText(QString::fromStdString(*alert.message));
    if (alert.info) box.setInformativeText(QString::fromStdString(*alert.info));
    const auto count = alert.buttons ? alert.buttons->size() : 0;
    for (std::size_t i = 0; i < std::max<std::size_t>(1, count); ++i) {
        auto* model = count ? reinterpret_cast<NSViewObj*>((*alert.buttons)[i]) : nullptr;
        auto title = model ? QString::fromStdString(*model->title) : QMessageBox::tr("OK");
        auto* button = box.addButton(title.replace("&", "&&"),
            i == 0 ? QMessageBox::AcceptRole : QMessageBox::ActionRole);
        button->setEnabled(!model || model->enabled);
        // Platform button layouts may change the visual order. Cocoa returns
        // the index in addButtonWithTitle: order, starting at 1000.
        button->setProperty("finnResponse", int(1000 + i));
        const auto* key = model ? model->key_equivalent : nullptr;
        if (i == 0 || (key && *key == "\r")) box.setDefaultButton(button);
        if (count <= 1 || (key && *key == "\x1b") || title == QMessageBox::tr("Cancel"))
            box.setEscapeButton(button);
    }
}

std::intptr_t alert_response(const QMessageBox& box) {
    auto* button = box.clickedButton();
    return button ? button->property("finnResponse").toInt() : 0;
}

void nsalert_beginSheet(ObjcId self, ObjcSel, ObjcId window, void* completion) {
    if (!ensure_qapp() || !finn_objc_isKindOfClass(window, g_cls_nswindow)) return;
    auto* parent = reinterpret_cast<NSWindowObj*>(window)->window;
    if (!parent) return;
    auto handler = own_block(completion);
    if (completion && (!handler || !handler->invoke)) {
        std::fprintf(stderr, "finn-darwin: NSAlert could not copy its completion handler\n");
        return;
    }
    auto* box = new QMessageBox(parent);
    box->setAttribute(Qt::WA_DeleteOnClose);
    configure_alert(*box, *reinterpret_cast<NSAlertObj*>(self));
    if (handler) {
        QObject::connect(box, &QDialog::finished, box, [handler, box](int) {
            auto* pool = finn_objc_autoreleasePoolPush();
            using Completion = void (*)(void*, std::intptr_t);
            Completion invoke;
            std::memcpy(&invoke, &handler->invoke, sizeof(invoke));
            invoke(handler.get(), alert_response(*box));
            finn_objc_autoreleasePoolPop(pool);
        }, Qt::SingleShotConnection);
    }
    box->open();
}
#endif

std::intptr_t nsalert_runModal(ObjcId self, ObjcSel) {
    auto* a = reinterpret_cast<NSAlertObj*>(self);
    const std::string msg = a->message ? *a->message : "";
    const std::string info = a->info ? *a->info : "";
    std::fprintf(stderr, "finn-darwin: NSAlert runModal: %s%s%s\n", msg.c_str(),
                 info.empty() ? "" : " — ", info.c_str());
    // Headless/offscreen runs have nobody to click the button; tests that
    // drive past startup alerts opt in explicitly.
    if (const char* auto_dismiss = std::getenv("FINN_DARWIN_ALERT_AUTO_DISMISS");
        auto_dismiss && std::string(auto_dismiss) == "1") {
        std::fprintf(stderr, "finn-darwin: NSAlert auto-dismissed (FINN_DARWIN_ALERT_AUTO_DISMISS=1)\n");
        return 1000;  // NSAlertFirstButtonReturn
    }
#ifdef FINN_DARWIN_QT6
    if (!ensure_qapp()) return 0;
    QMessageBox box;
    configure_alert(box, *a);
    box.exec();
    return alert_response(box);
#else
    std::fprintf(stderr, "finn-darwin: NSAlert requires a Qt display for user input\n");
    return 0;
#endif
}

ObjcId nscolor_rgba(ObjcId, ObjcSel, double r, double g, double b, double a) {
    auto* c = reinterpret_cast<NSColorObj*>(
        finn_objc_alloc_object(g_cls_nscolor, sizeof(NSColorObj)));
    c->r = r; c->g = g; c->b = b; c->a = a;
    return reinterpret_cast<ObjcId>(c);
}
ObjcId nscolor_white(ObjcId s, ObjcSel sel) { return nscolor_rgba(s, sel, 1, 1, 1, 1); }
ObjcId nscolor_black(ObjcId s, ObjcSel sel) { return nscolor_rgba(s, sel, 0, 0, 0, 1); }
ObjcId nscolor_clear(ObjcId s, ObjcSel sel) { return nscolor_rgba(s, sel, 0, 0, 0, 0); }

double nsfont_system_size(ObjcId, ObjcSel) { return 13.; }
ObjcId nsfont_system(ObjcId, ObjcSel, double size) {
    auto* f = reinterpret_cast<NSFontObj*>(
        finn_objc_alloc_object(g_cls_nsfont, sizeof(NSFontObj)));
    f->family = new std::string("Fixel Display");
    f->size = size == 0 ? nsfont_system_size(nullptr, nullptr) : size;
    f->weight = 0;
    return reinterpret_cast<ObjcId>(f);
}

ObjcId nsfont_named(ObjcId, ObjcSel, ObjcId name, double size) {
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    const auto family = nsstring_to_utf8(name);
    if (!family.empty() && QFontDatabase::families().contains(QString::fromStdString(family), Qt::CaseInsensitive)) {
        auto font = nsfont_system(nullptr, nullptr, size);
        *reinterpret_cast<NSFontObj*>(font)->family = family;
        return finn_objc_autorelease(font);
    }
    std::fprintf(stderr, "finn-darwin: font unavailable: %s\n", family.c_str());
#else
    (void)name; (void)size;
#endif
    return nullptr;
}

ObjcId nsfont_system_weight(ObjcId, ObjcSel, double size, double weight) {
    ObjcId font = nsfont_system(nullptr, nullptr, size);
    if (font) {
        auto* f = reinterpret_cast<NSFontObj*>(font);
        f->weight = weight;
    }
    return font;
}

ObjcId nscolor_white_alpha(ObjcId self, ObjcSel sel, double white, double alpha) {
    return nscolor_rgba(self, sel, white, white, white, alpha);
}

ObjcId nscolor_labelColor(ObjcId self, ObjcSel sel) {
    bool dark = false;
#ifdef FINN_DARWIN_QT6
    dark = finn::ui::FinnThemeManager::instance().isDark();
#endif
    const double v = dark ? 1.0 : 0.0;
    const std::string_view name = sel ? finn_sel_getName(sel) : "";
    const double alpha = name == "secondaryLabelColor" ? 0.68 : name == "tertiaryLabelColor" ? 0.42 : 1.0;
    return dynamic_color(nscolor_rgba(self, sel, v, v, v, alpha), NSColorObj::Source::Label);
}

// Boxes created in guest code can switch between a separator and a
// custom shape after init. Paint at the current bounds and theme on
// every draw so a resize or appearance change keeps the same object.
struct Box {
    NSViewObj view;
    std::uintptr_t type;
    double width;
    double radius;
    ObjcId fill;
    ObjcId border;
};

void configure_box(Box* box) {
    box->width = 1;
    box->fill = nscolor_clear(nullptr, nullptr);
    box->border = nscolor_labelColor(nullptr, finn_sel_registerName("secondaryLabelColor"));
}

void draw_box(ObjcId self, ObjcSel, DarwinRect bounds) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    const auto& box = *reinterpret_cast<const Box*>(self);
    auto& painter = *current_painter;
    const auto [w, h] = bounds.size;
    if (w <= 0 || h <= 0) return;
    if (box.type == 2) {
        const auto color = finn::ui::FinnThemeManager::instance().tokens().hair;
        const double pixel = 1.0 / painter.device()->devicePixelRatioF();
        const auto center = [pixel](double length) {
            return std::floor(length / (2 * pixel)) * pixel;
        };
        if (w >= h) painter.fillRect(QRectF(0, center(h), w, pixel), color);
        else painter.fillRect(QRectF(center(w), 0, pixel, h), color);
        return;
    }
    const double width = std::min({box.width, w, h});
    if (width > 0 && box.border)
        painter.setPen(QPen(resolved_color(*reinterpret_cast<NSColorObj*>(box.border)), width));
    else painter.setPen(Qt::NoPen);
    if (box.fill) painter.setBrush(resolved_color(*reinterpret_cast<NSColorObj*>(box.fill)));
    else painter.setBrush(Qt::NoBrush);
    const auto radius = std::min(box.radius, (std::min(w, h) - width) * 0.5);
    painter.drawRoundedRect(QRectF(width * 0.5, width * 0.5, w - width, h - width), radius, radius);
#else
    (void)self; (void)bounds;
#endif
}

void register_boxes() {
    auto* cls = finn_objc_allocateClassPair(g_cls_nsview, "NSBox", sizeof(Box) - sizeof(NSViewObj));
    cls->cpp_destructor = [](ObjcId obj) {
        auto& box = *reinterpret_cast<Box*>(obj);
        finn_objc_release(box.fill);
        finn_objc_release(box.border);
        nsview_dtor(obj);
    };
    auto add = [cls](const char* name, auto fn) {
        finn_class_addMethod(cls, finn_sel_registerName(name), to_imp(fn));
    };
    add("initWithFrame:", +[](ObjcId s, ObjcSel, DarwinRect frame) {
        configure_box(reinterpret_cast<Box*>(s));
        return nsview_initWithFrame(s, nullptr, frame);
    });
    add("drawRect:", &draw_box);
    add("boxType", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Box*>(s)->type; });
    add("setBoxType:", +[](ObjcId s, ObjcSel, std::uintptr_t type) {
        reinterpret_cast<Box*>(s)->type = type;
        nsview_setNeedsDisplay(s, nullptr, 1);
    });
    add("borderWidth", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Box*>(s)->width; });
    add("cornerRadius", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Box*>(s)->radius; });
    auto size = +[](ObjcId s, ObjcSel sel, double value) {
        if (!std::isfinite(value)) return;
        auto& box = *reinterpret_cast<Box*>(s);
        auto& field = std::string_view(finn_sel_getName(sel)) == "setBorderWidth:" ? box.width : box.radius;
        field = std::max(0.0, value);
        nsview_setNeedsDisplay(s, nullptr, 1);
    };
    add("setBorderWidth:", size);
    add("setCornerRadius:", size);
    add("fillColor", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Box*>(s)->fill; });
    add("borderColor", +[](ObjcId s, ObjcSel) { return reinterpret_cast<Box*>(s)->border; });
    auto color = +[](ObjcId s, ObjcSel sel, ObjcId value) {
        if (value && !finn_objc_isKindOfClass(value, g_cls_nscolor)) return;
        auto& box = *reinterpret_cast<Box*>(s);
        auto& field = std::string_view(finn_sel_getName(sel)) == "setFillColor:" ? box.fill : box.border;
        finn_objc_retain(value);
        finn_objc_release(field);
        field = value;
        nsview_setNeedsDisplay(s, nullptr, 1);
    };
    add("setFillColor:", color);
    add("setBorderColor:", color);
    finn_objc_registerClassPair(cls);
}

ObjcId nscolor_colorWithName_dynamicProvider(ObjcId self, ObjcSel sel, ObjcId,
                                             ObjcId provider) {
    if (provider) {
        auto* layout = reinterpret_cast<DarwinBlockLayout*>(provider);
        if (layout && layout->invoke) {
            using ProviderFn = ObjcId (*)(void*, ObjcId);
            ProviderFn provider_fn = nullptr;
            std::memcpy(&provider_fn, &layout->invoke, sizeof(provider_fn));
            ObjcId resolved = provider_fn(provider, nullptr);
            if (resolved) return resolved;
        }
    }
    return nscolor_white(self, sel);
}

ObjcId nsimage_imageWithSize_flipped_drawingHandler(ObjcId, ObjcSel, DarwinSize size,
                                                    signed char flipped, ObjcId handler) {
#ifdef FINN_DARWIN_QT6
    if (!handler || !(size.width > 0 && size.width <= 1024 &&
                      size.height > 0 && size.height <= 1024)) return nullptr;
    auto* block = reinterpret_cast<DarwinBlockLayout*>(handler);
    if (!block->invoke || !ensure_qapp()) return nullptr;
    // Rasterise once while the block and its captures are still live. Keep
    // the backing scale independent of the screen hosting the status item.
    constexpr int scale = 2;
    QImage pixels(int(std::ceil(size.width * scale)), int(std::ceil(size.height * scale)),
                  QImage::Format_RGBA8888);
    if (pixels.isNull()) return nullptr;
    pixels.fill(Qt::transparent);
    {
        QPainter paint(&pixels);
        paint.setRenderHints(QPainter::Antialiasing | QPainter::TextAntialiasing);
        paint.setBrush(Qt::black);
        paint.scale(scale, scale);
        if (!flipped) {
            paint.translate(0, size.height);
            paint.scale(1, -1);
        }
        DrawingScope drawing(paint);
        using HandlerFn = signed char (*)(void*, DarwinRect);
        HandlerFn invoke = nullptr;
        std::memcpy(&invoke, &block->invoke, sizeof(invoke));
        if (!invoke(handler, DarwinRect{{0, 0}, size})) return nullptr;
    }
    ObjcId img = finn_objc_alloc_object(g_cls_nsimage, sizeof(NSImageObj));
    if (!img) return nullptr;
    auto* obj = reinterpret_cast<NSImageObj*>(img);
    obj->size = size;
    obj->valid = true;
    obj->bitmap = new CatalogImage{unsigned(pixels.width()), unsigned(pixels.height()), scale,
                                   false, {}};
    obj->bitmap->rgba.assign(pixels.constBits(), pixels.constBits() + pixels.sizeInBytes());
    return finn_objc_autorelease(img);
#else
    (void)size; (void)flipped; (void)handler;
    return nullptr;
#endif
}

}  // namespace

Grid*& view_grid(ObjcId obj) { return reinterpret_cast<NSViewObj*>(obj)->grid; }

#ifdef FINN_DARWIN_QT6
static QFont drawing_font(ObjcId font) {
    QFont result = QApplication::font();
    if (finn_objc_isKindOfClass(font, g_cls_nsfont)) {
        const auto* f = reinterpret_cast<NSFontObj*>(font);
        if (f->family) result.setFamily(QString::fromStdString(*f->family));
        if (f->size > 0 && f->size <= 4096) result.setPixelSize(std::max(1, qRound(f->size)));
        result.setWeight(f->weight >= 0.4 ? QFont::Bold : f->weight >= 0.3 ? QFont::DemiBold :
                         f->weight >= 0.23 ? QFont::Medium : f->weight <= -0.4 ? QFont::Light : QFont::Normal);
    }
    return result;
}
#endif

bool darwin_measure_text(const std::string& text, ObjcId font, double& width, double& height) {
#ifdef FINN_DARWIN_QT6
    (void)ensure_qapp();
    const QFontMetricsF metrics(drawing_font(font));
    width = metrics.horizontalAdvance(QString::fromStdString(text));
    height = metrics.height();
    return true;
#else
    (void)text; (void)font; (void)width; (void)height;
    return false;
#endif
}

void darwin_draw_text(const std::string& text, double x, double y, double width, double height,
                      ObjcId font, ObjcId color, ObjcId paragraph) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter || !std::isfinite(x) || !std::isfinite(y) ||
        !(width > 0 && width <= 1e6 && height > 0 && height <= 1e6)) return;
    auto& p = *current_painter;
    p.save();
    // QPainter also flips glyphs when the guest origin is at the bottom.
    // Cancel that reflection within the destination rectangle only.
    if (p.worldTransform().m22() < 0) {
        p.translate(0, y + y + height);
        p.scale(1, -1);
    }
    p.setFont(drawing_font(font));
    if (finn_objc_isKindOfClass(color, g_cls_nscolor))
        p.setPen(resolved_color(*reinterpret_cast<NSColorObj*>(color)));
    auto alignment = layout::TextAlignment::left;
    if (paragraph && finn_objc_respondsToSelector(paragraph, finn_sel_registerName("alignment")))
        alignment = static_cast<layout::TextAlignment>(objc_send_name<std::int64_t>(paragraph, "alignment"));
    const auto align = alignment == layout::TextAlignment::center ? Qt::AlignHCenter :
                       alignment == layout::TextAlignment::right ? Qt::AlignRight : Qt::AlignLeft;
    p.drawText(QRectF(x, y, width, height), align | Qt::AlignVCenter, QString::fromStdString(text));
    p.restore();
#else
    (void)text; (void)x; (void)y; (void)width; (void)height;
    (void)font; (void)color; (void)paragraph;
#endif
}


void darwin_fill_rect(double x, double y, double width, double height, unsigned operation) {
#ifdef FINN_DARWIN_QT6
    if (!current_painter) return;
    auto& p = *current_painter;
    p.save();
    switch (operation) {
    case 0: p.setCompositionMode(QPainter::CompositionMode_Clear); break;
    case 1: p.setCompositionMode(QPainter::CompositionMode_Source); break;
    case 2: p.setCompositionMode(QPainter::CompositionMode_SourceOver); break;
    case 5: p.setCompositionMode(QPainter::CompositionMode_SourceAtop); break;
    default: p.restore(); return;
    }
    p.fillRect(QRectF(x, y, width, height), p.brush());
    p.restore();
#else
    (void)x; (void)y; (void)width; (void)height; (void)operation;
#endif
}

void refresh_window_toolbar(ObjcId window) {
#ifdef FINN_DARWIN_QT6
    auto* w = reinterpret_cast<NSWindowObj*>(window);
    if (!w || !w->window) return;
    auto* stack = w->window->findChild<QVBoxLayout*>(QStringLiteral("finn_guest_stack"));
    if (!stack) return;
    auto entries = toolbar_entries(w->toolbar);
    auto*& strip = w->toolbar_widget;
    if (entries.empty()) {
        if (strip) {
            strip->hide();
            stack->removeWidget(strip);
            strip->deleteLater();
            strip = nullptr;
        }
        return;
    }
    if (!strip) {
        strip = new QToolBar(w->window);
        strip->setObjectName(QStringLiteral("finn_guest_toolbar"));
        strip->setMovable(false);
        strip->setFloatable(false);
        strip->setIconSize(QSize(16, 16));
        strip->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
        stack->insertWidget(1, strip);
        strip->show();
    }
    auto actions = strip->actions();
    if (std::size_t(actions.size()) != entries.size()) {
        for (auto* action : actions) {
            strip->removeAction(action);
            action->deleteLater();
        }
        actions.clear();
        for (std::size_t i = 0; i < entries.size(); ++i) {
            auto* action = strip->addAction(QString());
            QObject::connect(action, &QAction::triggered, strip, [w, i] {
                if (!activate_toolbar_item(w->toolbar, i))
                    refresh_window_toolbar(reinterpret_cast<ObjcId>(w));
            });
            actions.push_back(action);
        }
    }
    for (std::size_t i = 0; i < entries.size(); ++i) {
        const auto& entry = entries[i];
        auto* action = actions[qsizetype(i)];
        action->setText(QString::fromStdString(entry.label).replace("&", "&&"));
        action->setEnabled(entry.enabled);
        action->setCheckable(entry.selectable);
        action->setChecked(entry.selected);
        QIcon icon;
        if (finn_objc_isKindOfClass(entry.image, g_cls_nsimage)) {
            auto* image = reinterpret_cast<NSImageObj*>(entry.image);
            if (image->bitmap) {
                auto tint = strip->palette().buttonText().color();
                icon = QIcon(QPixmap::fromImage(image_pixels(*image, tint)));
            } else if (image->path) icon = QIcon(QString::fromStdString(*image->path));
        }
        action->setIcon(icon);
    }
    stack->activate();
#else
    (void)window;
#endif
}

bool window_toolbar_item_visible(ObjcId window, std::size_t index) {
#ifdef FINN_DARWIN_QT6
    auto* strip = reinterpret_cast<NSWindowObj*>(window)->toolbar_widget;
    if (!strip || !strip->isVisible()) return false;
    strip->layout()->activate();
    const auto actions = strip->actions();
    if (index >= std::size_t(actions.size())) return false;
    auto* widget = strip->widgetForAction(actions[qsizetype(index)]);
    return widget && widget->isVisibleTo(strip);
#else
    (void)window;
    (void)index;
    return false;
#endif
}

void darwin_timer_schedule(void* timer) {
    nstimer_schedule(reinterpret_cast<ObjcId>(timer));
}

bool darwin_apply_control_binding(ObjcId obj, std::string_view name, ObjcId value, BindingState state) {
    if (name == "content" && finn_objc_isKindOfClass(obj, finn_objc_getClass("NSPopUpButton"))) {
        auto* control = reinterpret_cast<NSViewObj*>(obj);
        constexpr unsigned empty_content = 32;
        if (state != BindingState::Removed) {
            popup_clear(obj, nullptr);
            if (state == BindingState::Active &&
                finn_objc_isKindOfClass(value, finn_objc_getClass("NSArray")))
                popup_add_titles(obj, nullptr, value);
        }
        if (state != BindingState::Removed && !popup_count(obj, nullptr))
            control->disabled_by_binding |= empty_content;
        else control->disabled_by_binding &= ~empty_content;
        nscontrol_setEnabled(obj, nullptr, control->enabled);
        return true;
    }
    const unsigned flag = name == "enabled" ? 1 : name == "enabled2" ? 2 : name == "value" ? 4 :
                          name == "selectedIndex" ? 8 : name == "selectedTag" ? 16 : 0;
    if (!flag || !finn_objc_isKindOfClass(obj, g_cls_nscontrol)) return false;
    auto* v = reinterpret_cast<NSViewObj*>(obj);
    const bool gate = name == "enabled" || name == "enabled2";
    const bool disabled = state == BindingState::Unavailable ||
        (state == BindingState::Active && gate && !objc_send_name<signed char>(value, "boolValue"));
    if (disabled) v->disabled_by_binding |= flag;
    else v->disabled_by_binding &= ~flag;
    nscontrol_setEnabled(obj, nullptr, v->enabled);
    if (gate || state != BindingState::Active) return true;
    if (name == "value") {
        if (finn_objc_isKindOfClass(obj, g_cls_nsbutton))
            nsbutton_setState(obj, nullptr, objc_send_name<signed char>(value, "boolValue"));
        else if (finn_objc_isKindOfClass(obj, g_cls_nstextfield))
            nstextfield_setStringValue(obj, nullptr, value);
        else return false;
        return true;
    }
    if (name == "selectedIndex" && finn_objc_isKindOfClass(obj, finn_objc_getClass("NSSegmentedControl"))) {
        segment_select(obj, nullptr, objc_send_name<std::intptr_t>(value, "integerValue"));
        return true;
    }
    if (finn_objc_isKindOfClass(obj, finn_objc_getClass("NSPopUpButton"))) {
        const auto n = objc_send_name<std::intptr_t>(value, "integerValue");
        if (name == "selectedTag") popup_select_tag(obj, nullptr, n);
        else popup_select_index(obj, nullptr, n);
        return true;
    }
    return false;
}

bool darwin_status_image_source(void* image, std::string* source) {
    if (source) source->clear();
    if (!finn_objc_isKindOfClass(static_cast<ObjcId>(image), g_cls_nsimage)) return false;
    auto* img = reinterpret_cast<NSImageObj*>(image);
    if (!source) return true;
    if (img->path && !img->path->empty()) {
        *source = *img->path;
        return true;
    }
#ifdef FINN_DARWIN_QT6
    if (img->status_source) {
        *source = *img->status_source;
    } else if (img->bitmap) {
        QImage pixels = image_pixels(*img, Qt::black);
        if (pixels.width() > macos_menu::kStatusMaxWidth || pixels.height() > macos_menu::kStatusMaxHeight)
            pixels = pixels.scaled(macos_menu::kStatusMaxWidth, macos_menu::kStatusMaxHeight,
                                   Qt::KeepAspectRatio, Qt::SmoothTransformation);
        if (pixels.isNull()) return true;
        pixels = pixels.convertToFormat(QImage::Format_RGBA8888);
        QByteArray raw;
        raw.append(char(pixels.width()));
        raw.append(char(pixels.height()));
        if (img->is_template) {
            for (qsizetype i = 3; i < pixels.sizeInBytes(); i += 4)
                raw.append(char(pixels.constBits()[i]));
        } else {
            raw.append(reinterpret_cast<const char*>(pixels.constBits()), pixels.sizeInBytes());
        }
        *source = std::string(img->is_template ? macos_menu::kStatusMask : macos_menu::kStatusBitmap) +
                  raw.toBase64().toStdString();
        // The status poller runs even when the image has not changed.
        img->status_source = new std::string(*source);
    }
#endif
    return true;
}

bool darwin_run_on_main_sync(std::function<void()> action) {
    if (darwin_is_main_thread()) {
        action();
        return true;
    }
#ifdef FINN_DARWIN_QT6
    std::future<void> delivered;
    {
        std::lock_guard lock(main_queue_mutex);
        if (!main_queue_target) return false;
        auto completion = std::make_shared<std::promise<void>>();
        delivered = completion->get_future();
        if (!QMetaObject::invokeMethod(main_queue_target, [action = std::move(action), completion] {
                auto* pool = finn_objc_autoreleasePoolPush();
                action();
                finn_objc_autoreleasePoolPop(pool);
                completion->set_value();
            }, Qt::QueuedConnection)) return false;
    }
    try {
        delivered.get();
        return true;
    } catch (const std::future_error&) {
        // The event loop stopped before taking the call.
        return false;
    }
#else
    return false;
#endif
}

bool appkit_qt_backend_available() {
#ifdef FINN_DARWIN_QT6
    return true;
#else
    return false;
#endif
}

// macOS global menu bar surface for tests and the loader. The wire format
// and file locations live in common/macos_menu_bar.hpp / common/paths.hpp.
bool darwin_publish_macos_menu_bar() { return macos_menu_publish(); }
void darwin_unpublish_macos_menu_bar() { macos_menu_unpublish(); }
bool darwin_dispatch_macos_menu_action(const std::string& path) {
    return macos_menu_dispatch(path);
}
std::string darwin_serialize_main_menu() { return macos_menu_serialize_main(); }
bool darwin_macos_menu_bar_global() { return macos_menu_global_mode(); }
bool darwin_publish_macos_status_menus() { return macos_menu_publish_status(); }
void darwin_unpublish_macos_status_menus() { macos_menu_unpublish_status(); }
bool darwin_dispatch_macos_status_menu_action(int status_index, const std::string& path) {
    return macos_menu_dispatch_status(status_index, path);
}
bool darwin_dispatch_macos_popup_menu_action(const std::string& path) {
    return macos_menu_dispatch_popup(path);
}
std::string darwin_serialize_popup_menu() { return g_popup_text; }
std::string darwin_serialize_status_menus() { return macos_menu_serialize_status(); }
void darwin_register_status_item(void* item, void* menu, const std::string& title) {
    macos_menu_register_status(reinterpret_cast<ObjcId>(item),
                               reinterpret_cast<ObjcId>(menu), title);
}

void init_appkit(int argc, char** argv) {
    g_qt_argc = argc;
    g_qt_argv = argv;
    if (g_cls_nsapp) return;

    ObjcClass* nsobj = finn_objc_getClass("NSObject");

#ifdef FINN_DARWIN_QT6
    finn_class_addMethod(nsobj, finn_sel_registerName("performSelectorOnMainThread:withObject:waitUntilDone:"),
                         to_imp(&perform_on_main));
#endif
    // NSApplication
    g_cls_nsapp = finn_objc_allocateClassPair(nsobj, "NSApplication", sizeof(NSAppObj));
    finn_class_addClassMethod(g_cls_nsapp, finn_sel_registerName("sharedApplication"), to_imp(&nsapp_shared));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("setDelegate:"), to_imp(&nsapp_setDelegate));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("delegate"), to_imp(&nsapp_delegate));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("setActivationPolicy:"), to_imp(&nsapp_setActivationPolicy));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("setAppearance:"), to_imp(&nsapp_setAppearance));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("activateIgnoringOtherApps:"), to_imp(&nsapp_activateIgnoringOtherApps));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("unhideWithoutActivation"),
                         to_imp(&nsapp_unhide_without_activation));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("setMainMenu:"), to_imp(&nsapp_setMainMenu));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("mainMenu"), to_imp(&nsapp_mainMenu));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("run"), to_imp(&nsapp_run));
    finn_class_addMethod(g_cls_nsapp, finn_sel_registerName("terminate:"), to_imp(&nsapp_terminate));
    finn_objc_registerClassPair(g_cls_nsapp);

    // NSView
    g_cls_nsview = finn_objc_allocateClassPair(nsobj, "NSView", sizeof(NSViewObj));
    g_cls_nsview->cpp_destructor = &nsview_dtor;
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("init"), to_imp(&nsview_init));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("isFlipped"),
                         to_imp(+[](ObjcId, ObjcSel) -> signed char { return 0; }));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("initWithFrame:"), to_imp(&nsview_initWithFrame));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("addSubview:"), to_imp(&nsview_addSubview));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("addSubview:positioned:relativeTo:"), to_imp(&nsview_positioned));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("removeFromSuperview"), to_imp(&nsview_removeFromSuperview));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("alphaValue"), to_imp(&nsview_alphaValue));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setAlphaValue:"), to_imp(&nsview_setAlphaValue));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("fittingSize"), to_imp(&nsview_fittingSize));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("subviews"), to_imp(&nsview_subviews));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("addTrackingArea:"),
                         to_imp(&nsview_addTrackingArea));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("topAnchor"), to_imp(&nsview_topAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("leftAnchor"), to_imp(&nsview_leftAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("bottomAnchor"), to_imp(&nsview_bottomAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("rightAnchor"), to_imp(&nsview_rightAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("leadingAnchor"), to_imp(&nsview_leadingAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("trailingAnchor"), to_imp(&nsview_trailingAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("widthAnchor"), to_imp(&nsview_widthAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("heightAnchor"), to_imp(&nsview_heightAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("centerXAnchor"), to_imp(&nsview_centerXAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("centerYAnchor"), to_imp(&nsview_centerYAnchor));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setTranslatesAutoresizingMaskIntoConstraints:"),
                         to_imp(&nsview_setTranslatesAutoresizingMaskIntoConstraints));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("translatesAutoresizingMaskIntoConstraints"),
                         to_imp(&nsview_translatesAutoresizingMaskIntoConstraints));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("convertRect:fromView:"),
                         to_imp(&nsview_convertRectFromView));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("convertRect:toView:"),
                         to_imp(&nsview_convertRectToView));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setNeedsDisplay:"),
                         to_imp(&nsview_setNeedsDisplay));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setNeedsDisplayInRect:"),
                         to_imp(&nsview_setNeedsDisplayInRect));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("convertPoint:fromView:"),
                         to_imp(&nsview_convertPointFromView));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("convertPoint:toView:"),
                         to_imp(&nsview_convertPointToView));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("bounds"),
                         to_imp(&nsview_bounds));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("window"),
                         to_imp(&nsview_window));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setNeedsLayout:"),
                         to_imp(&nsview_setNeedsLayout));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("needsLayout"),
                         to_imp(&nsview_needsLayout));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("layoutSubtreeIfNeeded"),
                         to_imp(&nsview_layoutSubtreeIfNeeded));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("close"),
                         to_imp(&nsview_close));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setAutoresizingMask:"),
                         to_imp(&nsview_setAutoresizingMask));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("autoresizingMask"),
                         to_imp(&nsview_autoresizingMask));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("trackingAreas"),
                         to_imp(&nsview_trackingAreas));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("safeAreaLayoutGuide"),
                         to_imp(&nsview_safeAreaLayoutGuide));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setToolTip:"),
                         to_imp(&nsview_setToolTip));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("identifier"), to_imp(&nsview_identifier));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setIdentifier:"), to_imp(&nsview_setIdentifier));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("toolTip"),
                         to_imp(&nsview_toolTip));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setAccessibilityLabel:"),
                         to_imp(&nsview_setAccessibilityLabel));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("accessibilityLabel"),
                         to_imp(&nsview_accessibilityLabel));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setAccessibilityHelp:"),
                         to_imp(&nsview_setAccessibilityHelp));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("accessibilityHelp"),
                         to_imp(&nsview_accessibilityHelp));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setMenu:"),
                         to_imp(&nsview_setMenu));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("menu"),
                         to_imp(&nsview_menu));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("addConstraint:"),
                         to_imp(&nsview_addConstraint));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("removeConstraint:"),
                         to_imp(&nsview_removeConstraint));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("safeAreaInsets"),
                         to_imp(&nsview_safeAreaInsets));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("additionalSafeAreaInsets"),
                         to_imp(&nsview_safeAreaInsets));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setAdditionalSafeAreaInsets:"),
                         to_imp(&nsview_setAdditionalSafeAreaInsets));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setContentHuggingPriority:forOrientation:"),
                         to_imp(&nsview_setHugging));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("contentHuggingPriorityForOrientation:"),
                         to_imp(&nsview_hugging));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setContentCompressionResistancePriority:forOrientation:"),
                         to_imp(&nsview_setResistance));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("contentCompressionResistancePriorityForOrientation:"),
                         to_imp(&nsview_resistance));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("intrinsicContentSize"),
                         to_imp(&nsview_intrinsicContentSize));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("invalidateIntrinsicContentSize"),
                         to_imp(&nsview_invalidateIntrinsicContentSize));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("superview"),
                         to_imp(&nsview_superview));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setFrameSize:"),
                         to_imp(&nsview_setFrameSize));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setFrameOrigin:"),
                         to_imp(&nsview_setFrameOrigin));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("addConstraints:"),
                         to_imp(&nsview_addConstraints));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("constraints"),
                         to_imp(&nsview_constraints));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setFrame:"), to_imp(&nsview_setFrame));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("frame"), to_imp(&nsview_frame));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setHidden:"), to_imp(&nsview_setHidden));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("isHidden"), to_imp(&nsview_isHidden));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setWantsLayer:"), to_imp(&nsview_setWantsLayer));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("wantsLayer"), to_imp(&nsview_wantsLayer));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("layer"), to_imp(&nsview_layer));
    finn_class_addMethod(g_cls_nsview, finn_sel_registerName("setLayer:"), to_imp(&nsview_setLayer));
    finn_objc_registerClassPair(g_cls_nsview);

    register_boxes();
    register_grid_classes(g_cls_nsview);

    // NSControl
    g_cls_nscontrol = finn_objc_allocateClassPair(g_cls_nsview, "NSControl");
    g_cls_nscontrol->cpp_destructor = &nsview_dtor;
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("setTarget:"), to_imp(&nscontrol_setTarget));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("target"), to_imp(&nscontrol_target));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("setAction:"), to_imp(&nscontrol_setAction));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("action"), to_imp(&nscontrol_action));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("sendAction:to:"), to_imp(&nscontrol_sendAction));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("setEnabled:"), to_imp(&nscontrol_setEnabled));
    finn_class_addMethod(g_cls_nscontrol, finn_sel_registerName("isEnabled"), to_imp(&nscontrol_isEnabled));
    finn_objc_registerClassPair(g_cls_nscontrol);

    // NSButton
    g_cls_nsbutton = finn_objc_allocateClassPair(g_cls_nscontrol, "NSButton");
    g_cls_nsbutton->cpp_destructor = &nsview_dtor;
    finn_class_addClassMethod(g_cls_nsbutton, finn_sel_registerName("checkboxWithTitle:target:action:"),
                              to_imp(&nsbutton_checkbox));
    finn_class_addClassMethod(g_cls_nsbutton, finn_sel_registerName("buttonWithTitle:target:action:"), to_imp(&nsbutton_buttonWithTitleTargetAction));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("initWithFrame:"), to_imp(&nsbutton_initWithFrame));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setTitle:"), to_imp(&nsbutton_setTitle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("title"), to_imp(&nsbutton_title));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setBordered:"), to_imp(&nsbutton_setBordered));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("isBordered"), to_imp(&nsbutton_isBordered));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setImage:"), to_imp(&nsbutton_setImage));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("image"), to_imp(&nsbutton_image));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setAlternateImage:"),
                         to_imp(&nsbutton_setAlternateImage));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("alternateImage"),
                         to_imp(&nsbutton_alternateImage));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setKeyEquivalent:"),
                         to_imp(&nsbutton_setKeyEquivalent));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("keyEquivalent"),
                         to_imp(&nsbutton_keyEquivalent));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setKeyEquivalentModifierMask:"),
                         to_imp(&nsbutton_setKeyEquivalentModifierMask));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("keyEquivalentModifierMask"),
                         to_imp(&nsbutton_keyEquivalentModifierMask));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setContentTintColor:"),
                         to_imp(&nsbutton_setContentTintColor));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("contentTintColor"),
                         to_imp(&nsbutton_contentTintColor));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("cell"),
                         to_imp(&nsbutton_cell));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("sendActionOn:"),
                         to_imp(&nsbutton_sendActionOn));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setImagePosition:"),
                         to_imp(&nsbutton_setImagePosition));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("imagePosition"),
                         to_imp(&nsbutton_imagePosition));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setAccessibilityTitle:"),
                         to_imp(&nsbutton_setAccessibilityTitle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("accessibilityTitle"),
                         to_imp(&nsbutton_accessibilityTitle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setAttributedTitle:"),
                         to_imp(&nsbutton_setAttributedTitle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("attributedTitle"),
                         to_imp(&nsbutton_attributedTitle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setButtonType:"), to_imp(&nsbutton_setButtonType));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("buttonType"), to_imp(&nsbutton_buttonType));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setState:"), to_imp(&nsbutton_setState));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("state"), to_imp(&nsbutton_state));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("setBezelStyle:"), to_imp(&nsbutton_setBezelStyle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("bezelStyle"), to_imp(&nsbutton_bezelStyle));
    finn_class_addMethod(g_cls_nsbutton, finn_sel_registerName("performClick:"), to_imp(&nsbutton_performClick));
    finn_objc_registerClassPair(g_cls_nsbutton);

    // NSTextField
    g_cls_nstextfield = finn_objc_allocateClassPair(g_cls_nscontrol, "NSTextField");
    g_cls_nstextfield->cpp_destructor = &nsview_dtor;
    finn_class_addClassMethod(g_cls_nstextfield, finn_sel_registerName("labelWithString:"), to_imp(&nstextfield_labelWithString));
    finn_class_addClassMethod(g_cls_nstextfield, finn_sel_registerName("textFieldWithString:"),
                              to_imp(&nstextfield_textFieldWithString));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setPlaceholderString:"), to_imp(&nstextfield_setPlaceholder));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("placeholderString"),
        to_imp(+[](ObjcId s, ObjcSel) { return reinterpret_cast<NSViewObj*>(s)->placeholder; }));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setRefusesFirstResponder:"),
                         to_imp(&nstextfield_refuse_focus));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("refusesFirstResponder"),
        to_imp(+[](ObjcId s, ObjcSel) -> signed char { return reinterpret_cast<NSViewObj*>(s)->refuses_first_responder; }));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setDelegate:"), to_imp(&nstextview_setDelegate));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("delegate"), to_imp(&nstextview_delegate));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("initWithFrame:"), to_imp(&nstextfield_initWithFrame));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setStringValue:"), to_imp(&nstextfield_setStringValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setObjectValue:"), to_imp(&nstextfield_setObjectValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setIntValue:"), to_imp(&nstextfield_setIntValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("formatter"), to_imp(&text_formatter));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setFormatter:"), to_imp(&set_text_formatter));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("integerValue"), to_imp(&nstextfield_integerValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setIntegerValue:"), to_imp(&nstextfield_setIntegerValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setAlignment:"), to_imp(&nstextfield_setAlignment));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("alignment"), to_imp(&nstextfield_alignment));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setFont:"), to_imp(&nstextview_setFont));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("font"), to_imp(&nstextview_font));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setTextColor:"), to_imp(&nstextfield_setTextColor));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("textColor"), to_imp(&nstextfield_textColor));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("stringValue"), to_imp(&nstextfield_stringValue));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("setEditable:"), to_imp(&nstextfield_setEditable));
    finn_class_addMethod(g_cls_nstextfield, finn_sel_registerName("isEditable"), to_imp(&nstextfield_isEditable));
    finn_objc_registerClassPair(g_cls_nstextfield);

    // NSTextView
    g_cls_nstextview = finn_objc_allocateClassPair(g_cls_nsview, "NSTextView");
    g_cls_nstextview->cpp_destructor = &nsview_dtor;
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("initWithFrame:"), to_imp(&nstextview_initWithFrame));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("setString:"), to_imp(&nstextview_setString));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("string"), to_imp(&nstextview_string));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("setEditable:"), to_imp(&nstextview_setEditable));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("isEditable"), to_imp(&nstextfield_isEditable));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("delegate"), to_imp(&nstextview_delegate));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("setDelegate:"), to_imp(&nstextview_setDelegate));
    finn_class_addMethod(g_cls_nstextview, finn_sel_registerName("setFont:"), to_imp(&nstextview_setFont));
    finn_objc_registerClassPair(g_cls_nstextview);

    // NSScrollView
    g_cls_nsscrollview = finn_objc_allocateClassPair(g_cls_nsview, "NSScrollView");
    g_cls_nsscrollview->cpp_destructor = &nsview_dtor;
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("initWithFrame:"), to_imp(&nsscrollview_initWithFrame));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("setDocumentView:"), to_imp(&nsscrollview_setDocumentView));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("documentView"), to_imp(&nsscrollview_documentView));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("setHasVerticalScroller:"), to_imp(&nsscrollview_setHasVScroller));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("hasVerticalScroller"), to_imp(&nsscrollview_hasVScroller));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("setHasHorizontalScroller:"), to_imp(&nsscrollview_setHasHScroller));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("setDrawsBackground:"),
                         to_imp(&nsview_setDrawsBackground));
    finn_class_addMethod(g_cls_nsscrollview, finn_sel_registerName("drawsBackground"),
                         to_imp(&nsview_drawsBackground));
    finn_objc_registerClassPair(g_cls_nsscrollview);

    // NSSlider
    g_cls_nsslider = finn_objc_allocateClassPair(g_cls_nscontrol, "NSSlider");
    g_cls_nsslider->cpp_destructor = &nsview_dtor;
    finn_class_addClassMethod(g_cls_nsslider, finn_sel_registerName("sliderWithValue:minValue:maxValue:target:action:"), to_imp(&nsslider_factory));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("initWithFrame:"), to_imp(&nsslider_initWithFrame));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("setMinValue:"), to_imp(&nsslider_setMinValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("minValue"), to_imp(&nsslider_minValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("setMaxValue:"), to_imp(&nsslider_setMaxValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("maxValue"), to_imp(&nsslider_maxValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("setDoubleValue:"), to_imp(&nsslider_setDoubleValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("doubleValue"), to_imp(&nsslider_doubleValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("setFloatValue:"), to_imp(&nsslider_setFloatValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("floatValue"), to_imp(&nsslider_floatValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("setIntValue:"), to_imp(&nsslider_setIntValue));
    finn_class_addMethod(g_cls_nsslider, finn_sel_registerName("intValue"), to_imp(&nsslider_intValue));
    finn_objc_registerClassPair(g_cls_nsslider);

    // NSProgressIndicator
    g_cls_nsprogress = finn_objc_allocateClassPair(g_cls_nsview, "NSProgressIndicator");
    g_cls_nsprogress->cpp_destructor = &nsview_dtor;
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("initWithFrame:"), to_imp(&nsprogress_initWithFrame));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("setMinValue:"), to_imp(&nsprogress_setMinValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("minValue"), to_imp(&nsslider_minValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("setMaxValue:"), to_imp(&nsprogress_setMaxValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("maxValue"), to_imp(&nsslider_maxValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("setDoubleValue:"), to_imp(&nsprogress_setDoubleValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("doubleValue"), to_imp(&nsslider_doubleValue));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("setIndeterminate:"), to_imp(&nsprogress_setIndeterminate));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("isIndeterminate"), to_imp(&nsprogress_isIndeterminate));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("startAnimation:"), to_imp(&nsprogress_startAnimation));
    finn_class_addMethod(g_cls_nsprogress, finn_sel_registerName("stopAnimation:"), to_imp(&nsprogress_stopAnimation));
    finn_objc_registerClassPair(g_cls_nsprogress);

    register_toolbar_classes(nsobj);

    // NSWindow
    g_cls_nswindow = finn_objc_allocateClassPair(nsobj, "NSWindow", sizeof(NSWindowObj));
    g_cls_nswindow->cpp_destructor = &nswindow_dtor;
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setToolbar:"), to_imp(&nswindow_set_toolbar));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("toolbar"), to_imp(+[](ObjcId s, ObjcSel) {
        return reinterpret_cast<NSWindowObj*>(s)->toolbar;
    }));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setToolbarStyle:"),
        to_imp(+[](ObjcId s, ObjcSel, std::intptr_t value) {
            reinterpret_cast<NSWindowObj*>(s)->toolbar_style = value;
        }));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("toolbarStyle"), to_imp(+[](ObjcId s, ObjcSel) {
        return reinterpret_cast<NSWindowObj*>(s)->toolbar_style;
    }));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("initWithContentRect:styleMask:backing:defer:"), to_imp(&nswindow_init));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setTitle:"), to_imp(&nswindow_setTitle));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("title"), to_imp(&nswindow_title));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("contentView"), to_imp(&nswindow_contentView));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("layoutIfNeeded"),
                         to_imp(&nswindow_layoutIfNeeded));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setContentView:"), to_imp(&nswindow_setContentView));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setMinSize:"), to_imp(&nswindow_setMinSize));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("minSize"), to_imp(&nswindow_minSize));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setDelegate:"), to_imp(&nswindow_setDelegate));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("delegate"), to_imp(&nswindow_delegate));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("contentViewController"), to_imp(&nswindow_contentViewController));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setContentViewController:"), to_imp(&nswindow_setContentViewController));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("windowController"), to_imp(&nswindow_windowController));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("makeKeyAndOrderFront:"), to_imp(&nswindow_makeKeyAndOrderFront));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("orderFront:"), to_imp(&nswindow_makeKeyAndOrderFront));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("orderOut:"), to_imp(&nswindow_orderOut));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("isVisible"), to_imp(&nswindow_isVisible));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("center"), to_imp(&nswindow_center));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("close"), to_imp(&nswindow_close));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setFrame:display:"), to_imp(&nswindow_setFrame));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setFrameOrigin:"), to_imp(&nswindow_setFrameOrigin));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("frameRectForContentRect:"), to_imp(&nswindow_frame_conversion));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("contentRectForFrameRect:"), to_imp(&nswindow_frame_conversion));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("frame"), to_imp(&nswindow_frame));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("screen"), to_imp(&nswindow_screen));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("occlusionState"),
                         to_imp(&nswindow_occlusionState));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setFrameTopLeftPoint:"),
                         to_imp(&nswindow_setFrameTopLeftPoint));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("convertRectFromScreen:"),
                         to_imp(&nswindow_convertRectFromScreen));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("convertRectToScreen:"),
                         to_imp(&nswindow_convertRectToScreen));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("invalidateShadow"),
                         to_imp(&nswindow_invalidateShadow));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("makeFirstResponder:"),
                         to_imp(&nswindow_makeFirstResponder));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("firstResponder"),
                         to_imp(&nswindow_firstResponder));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setLevel:"), to_imp(&nswindow_setLevel));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("level"), to_imp(&nswindow_level));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setCollectionBehavior:"),
                         to_imp(&nswindow_setCollectionBehavior));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("collectionBehavior"),
                         to_imp(&nswindow_collectionBehavior));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setAnimationBehavior:"),
                         to_imp(&nswindow_setAnimationBehavior));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("animationBehavior"),
                         to_imp(&nswindow_animationBehavior));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setOpaque:"),
                         to_imp(&nswindow_setOpaque));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("isOpaque"),
                         to_imp(&nswindow_isOpaque));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setMovableByWindowBackground:"),
                         to_imp(&nswindow_setMovableByWindowBackground));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("isMovableByWindowBackground"),
                         to_imp(&nswindow_isMovableByWindowBackground));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setBackgroundColor:"),
                         to_imp(&nswindow_setBackgroundColor));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("backgroundColor"),
                         to_imp(&nswindow_backgroundColor));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setHasShadow:"),
                         to_imp(&nswindow_setHasShadow));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("hasShadow"),
                         to_imp(&nswindow_hasShadow));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setIgnoresMouseEvents:"),
                         to_imp(&nswindow_setIgnoresMouseEvents));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("ignoresMouseEvents"),
                         to_imp(&nswindow_ignoresMouseEvents));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setReleasedWhenClosed:"),
                         to_imp(&nswindow_setReleasedWhenClosed));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("releasedWhenClosed"),
                         to_imp(&nswindow_releasedWhenClosed));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("isReleasedWhenClosed"),
                         to_imp(&nswindow_releasedWhenClosed));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("setAccessibilityElement:"),
                         to_imp(&nswindow_setAccessibilityElement));
    finn_class_addMethod(g_cls_nswindow, finn_sel_registerName("accessibilityElement"),
                         to_imp(&nswindow_accessibilityElement));
    finn_objc_registerClassPair(g_cls_nswindow);

    // NSWindowController
    if (!finn_objc_getClass("NSWindowController")) {
        g_cls_nswindowcontroller = finn_objc_allocateClassPair(
            nsobj, "NSWindowController", sizeof(NSWindowControllerObj));
        g_cls_nswindowcontroller->cpp_destructor = &nswindowcontroller_dtor;
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("init"),
                             to_imp(&nswindowcontroller_init));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("initWithWindow:"),
                             to_imp(&nswindowcontroller_initWithWindow));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("initWithWindowNibName:"),
                             to_imp(&nswindowcontroller_initWithWindowNibName));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("windowNibName"),
                             to_imp(&nswindowcontroller_windowNibName));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("isWindowLoaded"),
                             to_imp(&nswindowcontroller_isWindowLoaded));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("windowDidLoad"),
                             to_imp(&nswindowcontroller_windowDidLoad));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("showWindow:"),
                             to_imp(&nswindowcontroller_showWindow));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("window"),
                             to_imp(&nswindowcontroller_window));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("setWindow:"),
                             to_imp(&nswindowcontroller_setWindow));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("contentViewController"),
                             to_imp(&nswindowcontroller_contentViewController));
        finn_class_addMethod(g_cls_nswindowcontroller, finn_sel_registerName("setContentViewController:"),
                             to_imp(&nswindowcontroller_setContentViewController));
        finn_objc_registerClassPair(g_cls_nswindowcontroller);
    } else {
        g_cls_nswindowcontroller = finn_objc_getClass("NSWindowController");
    }

    // NSViewController (created here so the class carries the lazy-load
    // methods before any guest subclass is realized against it)
    if (!finn_objc_getClass("NSViewController")) {
        g_cls_nsviewcontroller = finn_objc_allocateClassPair(
            nsobj, "NSViewController", sizeof(NSViewControllerObj));
        g_cls_nsviewcontroller->cpp_destructor = &nsviewcontroller_dtor;
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("title"), to_imp(&controller_title));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("setTitle:"), to_imp(&controller_set_title));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("childViewControllers"), to_imp(&controller_children));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("setChildViewControllers:"), to_imp(&controller_set_children));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("parentViewController"), to_imp(&controller_parent));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("viewWillAppear"), to_imp(&controller_default_lifecycle));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("viewDidAppear"), to_imp(&controller_default_lifecycle));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("init"),
                             to_imp(&nsviewcontroller_init));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("loadView"),
                             to_imp(&nsviewcontroller_loadView));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("view"),
                             to_imp(&nsviewcontroller_view));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("setView:"),
                             to_imp(&nsviewcontroller_setView));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("viewDidLoad"),
                             to_imp(&nsviewcontroller_viewDidLoad));
        finn_class_addMethod(g_cls_nsviewcontroller,
                             finn_sel_registerName("representedObject"),
                             to_imp(&nsviewcontroller_representedObject));
        finn_class_addMethod(g_cls_nsviewcontroller,
                             finn_sel_registerName("setRepresentedObject:"),
                             to_imp(&nsviewcontroller_setRepresentedObject));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("setIdentifier:"),
                             to_imp(&nsviewcontroller_setIdentifier));
        finn_class_addMethod(g_cls_nsviewcontroller, finn_sel_registerName("identifier"),
                             to_imp(&nsviewcontroller_identifier));
        finn_objc_registerClassPair(g_cls_nsviewcontroller);
    } else {
        g_cls_nsviewcontroller = finn_objc_getClass("NSViewController");
    }

    // NSLayoutConstraint / NSLayoutGuide (recorded layout objects)
    if (!finn_objc_getClass("NSLayoutConstraint")) {
        g_cls_nslayoutconstraint = finn_objc_allocateClassPair(
            nsobj, "NSLayoutConstraint", sizeof(NSLayoutConstraintObj));
        g_cls_nslayoutconstraint->cpp_destructor = &nslayoutconstraint_dtor;
        finn_class_addClassMethod(
            g_cls_nslayoutconstraint,
            finn_sel_registerName("constraintWithItem:attribute:relatedBy:toItem:attribute:multiplier:constant:"),
            to_imp(&nslayoutconstraint_constraintWithItem));
        finn_class_addClassMethod(g_cls_nslayoutconstraint,
                                  finn_sel_registerName("activateConstraints:"),
                                  to_imp(&nslayoutconstraint_activateConstraints));
        finn_class_addClassMethod(g_cls_nslayoutconstraint,
                                  finn_sel_registerName("deactivateConstraints:"),
                                  to_imp(&nslayoutconstraint_deactivateConstraints));
        finn_class_addClassMethod(
            g_cls_nslayoutconstraint,
            finn_sel_registerName("constraintsWithVisualFormat:options:metrics:views:"),
            to_imp(&nslayoutconstraint_constraintsWithVisualFormat));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("firstItem"),
                             to_imp(&nslayoutconstraint_firstItem));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("firstAttribute"),
                             to_imp(&nslayoutconstraint_firstAttribute));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("relation"),
                             to_imp(&nslayoutconstraint_relation));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("secondItem"),
                             to_imp(&nslayoutconstraint_secondItem));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("secondAttribute"),
                             to_imp(&nslayoutconstraint_secondAttribute));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("multiplier"),
                             to_imp(&nslayoutconstraint_multiplier));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("constant"),
                             to_imp(&nslayoutconstraint_constant));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("isActive"),
                             to_imp(&nslayoutconstraint_isActive));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("setConstant:"),
                             to_imp(&nslayoutconstraint_setConstant));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("priority"),
                             to_imp(&nslayoutconstraint_priority));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("setPriority:"),
                             to_imp(&nslayoutconstraint_setPriority));
        finn_class_addMethod(g_cls_nslayoutconstraint, finn_sel_registerName("setActive:"),
                             to_imp(&nslayoutconstraint_setActive));
        finn_objc_registerClassPair(g_cls_nslayoutconstraint);
    } else {
        g_cls_nslayoutconstraint = finn_objc_getClass("NSLayoutConstraint");
    }
    if (!finn_objc_getClass("NSLayoutGuide")) {
        g_cls_nslayoutguide = finn_objc_allocateClassPair(
            nsobj, "NSLayoutGuide", sizeof(NSLayoutGuideObj));
        g_cls_nslayoutguide->cpp_destructor = &nslayoutguide_dtor;
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("owningView"),
                             to_imp(&nslayoutguide_owningView));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("layoutFrame"),
                             to_imp(&nslayoutguide_layoutFrame));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("topAnchor"), to_imp(&nsview_topAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("leftAnchor"), to_imp(&nsview_leftAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("bottomAnchor"), to_imp(&nsview_bottomAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("rightAnchor"), to_imp(&nsview_rightAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("leadingAnchor"), to_imp(&nsview_leadingAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("trailingAnchor"), to_imp(&nsview_trailingAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("widthAnchor"), to_imp(&nsview_widthAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("heightAnchor"), to_imp(&nsview_heightAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("centerXAnchor"), to_imp(&nsview_centerXAnchor));
        finn_class_addMethod(g_cls_nslayoutguide, finn_sel_registerName("centerYAnchor"), to_imp(&nsview_centerYAnchor));
        finn_objc_registerClassPair(g_cls_nslayoutguide);
    } else {
        g_cls_nslayoutguide = finn_objc_getClass("NSLayoutGuide");
    }

    // NSTableColumn / NSTableView (column storage; no table renderer yet)
    {
        ObjcClass* table_column = finn_objc_getClass("NSTableColumn");
        if (!table_column) {
            table_column = finn_objc_allocateClassPair(nsobj, "NSTableColumn",
                                                      sizeof(NSTableColumnObj));
            table_column->cpp_destructor = &nstablecolumn_dtor;
            finn_class_addMethod(table_column, finn_sel_registerName("init"),
                                 to_imp(&nstablecolumn_init));
            finn_class_addMethod(table_column, finn_sel_registerName("initWithIdentifier:"),
                                 to_imp(&nstablecolumn_initWithIdentifier));
            finn_class_addMethod(table_column, finn_sel_registerName("setIdentifier:"),
                                 to_imp(&nstablecolumn_setIdentifier));
            finn_class_addMethod(table_column, finn_sel_registerName("identifier"),
                                 to_imp(&nstablecolumn_identifier));
            finn_class_addMethod(table_column, finn_sel_registerName("setTitle:"),
                                 to_imp(&nstablecolumn_setTitle));
            finn_class_addMethod(table_column, finn_sel_registerName("title"),
                                 to_imp(&nstablecolumn_title));
            finn_class_addMethod(table_column, finn_sel_registerName("setWidth:"),
                                 to_imp(&nstablecolumn_setWidth));
            finn_class_addMethod(table_column, finn_sel_registerName("width"),
                                 to_imp(&nstablecolumn_width));
            finn_objc_registerClassPair(table_column);
        }
        ObjcClass* table_view = finn_objc_getClass("NSTableView");
        if (!table_view) {
            ObjcClass* super_cls = finn_objc_getClass("NSControl");
            if (!super_cls) super_cls = nsobj;
            table_view = finn_objc_allocateClassPair(super_cls, "NSTableView",
                                                    sizeof(NSTableViewObj));
            table_view->cpp_destructor = &nstableview_dtor;
            finn_class_addMethod(table_view, finn_sel_registerName("addTableColumn:"),
                                 to_imp(&nstableview_addTableColumn));
            finn_class_addMethod(table_view, finn_sel_registerName("removeTableColumn:"),
                                 to_imp(&nstableview_removeTableColumn));
            finn_class_addMethod(table_view, finn_sel_registerName("tableColumns"),
                                 to_imp(&nstableview_tableColumns));
            finn_class_addMethod(table_view, finn_sel_registerName("numberOfColumns"),
                                 to_imp(&nstableview_numberOfColumns));
            finn_class_addMethod(table_view, finn_sel_registerName("setDelegate:"),
                                 to_imp(&nstableview_setDelegate));
            finn_class_addMethod(table_view, finn_sel_registerName("delegate"),
                                 to_imp(&nstableview_delegate));
            finn_class_addMethod(table_view, finn_sel_registerName("setDataSource:"),
                                 to_imp(&nstableview_setDataSource));
            finn_class_addMethod(table_view, finn_sel_registerName("dataSource"),
                                 to_imp(&nstableview_dataSource));
            finn_objc_registerClassPair(table_view);
        }
        if (table_view) {
            finn_class_addMethod(table_view, finn_sel_registerName("numberOfRows"),
                                 to_imp(&nstableview_numberOfRows));
            finn_class_addMethod(table_view, finn_sel_registerName("reloadData"),
                                 to_imp(&nstableview_reloadData));
            finn_class_addMethod(table_view, finn_sel_registerName("scrollRowToVisible:"),
                                 to_imp(&nstableview_scrollRowToVisible));
            finn_class_addMethod(table_view, finn_sel_registerName("setAllowsColumnResizing:"),
                                 to_imp(&nstableview_setAllowsColumnResizing));
            finn_class_addMethod(table_view, finn_sel_registerName("allowsColumnResizing"),
                                 to_imp(&nstableview_allowsColumnResizing));
            finn_class_addMethod(table_view, finn_sel_registerName("setDoubleAction:"),
                                 to_imp(&nstableview_setDoubleAction));
            finn_class_addMethod(table_view, finn_sel_registerName("doubleAction"),
                                 to_imp(&nstableview_doubleAction));
            finn_class_addMethod(table_view, finn_sel_registerName("setBackgroundColor:"),
                                 to_imp(&nstableview_setBackgroundColor));
            finn_class_addMethod(table_view, finn_sel_registerName("backgroundColor"),
                                 to_imp(&nstableview_backgroundColor));
            finn_class_addMethod(table_view, finn_sel_registerName("setFloatsGroupRows:"),
                                 to_imp(&nstableview_setFloatsGroupRows));
            finn_class_addMethod(table_view, finn_sel_registerName("floatsGroupRows"),
                                 to_imp(&nstableview_floatsGroupRows));
            finn_class_addMethod(table_view, finn_sel_registerName("setHeaderView:"),
                                 to_imp(&nstableview_setHeaderView));
            finn_class_addMethod(table_view, finn_sel_registerName("headerView"),
                                 to_imp(&nstableview_headerView));
            finn_class_addMethod(table_view, finn_sel_registerName("setIntercellSpacing:"),
                                 to_imp(&nstableview_setIntercellSpacing));
            finn_class_addMethod(table_view, finn_sel_registerName("intercellSpacing"),
                                 to_imp(&nstableview_intercellSpacing));
            finn_class_addMethod(table_view, finn_sel_registerName("setRefusesFirstResponder:"),
                                 to_imp(&nstableview_setRefusesFirstResponder));
            finn_class_addMethod(table_view, finn_sel_registerName("refusesFirstResponder"),
                                 to_imp(&nstableview_refusesFirstResponder));
            finn_class_addMethod(table_view, finn_sel_registerName("setStyle:"),
                                 to_imp(&nstableview_setStyle));
            finn_class_addMethod(table_view, finn_sel_registerName("style"),
                                 to_imp(&nstableview_style));
        }
    }

    {
        ObjcClass* bezier = finn_objc_getClass("NSBezierPath");
        if (!bezier) {
            bezier = finn_objc_allocateClassPair(nsobj, "NSBezierPath",
                                                sizeof(NSBezierPathObj));
            finn_objc_registerClassPair(bezier);
        }
        g_cls_nsbezierpath = bezier;
        if (bezier) {
            bezier->cpp_destructor = &nsbezierpath_dtor;
            finn_class_addMethod(bezier, finn_sel_registerName("init"), to_imp(&nsbezierpath_init));
            finn_class_addMethod(bezier, finn_sel_registerName("currentPoint"), to_imp(&nsbezierpath_current));
            finn_class_addMethod(bezier, finn_sel_registerName("moveToPoint:"), to_imp(&nsbezierpath_move));
            finn_class_addMethod(bezier, finn_sel_registerName("lineToPoint:"), to_imp(&nsbezierpath_line));
            finn_class_addMethod(bezier, finn_sel_registerName("closePath"), to_imp(&nsbezierpath_close));
            finn_class_addMethod(bezier, finn_sel_registerName("appendBezierPathWithArcFromPoint:toPoint:radius:"),
                                 to_imp(&nsbezierpath_arc));
            finn_class_addMethod(bezier, finn_sel_registerName("appendBezierPathWithRoundedRect:xRadius:yRadius:"),
                                 to_imp(&nsbezierpath_appendRoundedRect));
            finn_class_addClassMethod(
                bezier, finn_sel_registerName("bezierPathWithRoundedRect:xRadius:yRadius:"),
                to_imp(&nsbezierpath_roundedRect));
            finn_class_addClassMethod(bezier, finn_sel_registerName("bezierPath"),
                                      to_imp(&nsbezierpath_empty));
            finn_class_addClassMethod(bezier, finn_sel_registerName("bezierPathWithRect:"),
                                      to_imp(&nsbezierpath_with_rect));
            finn_class_addClassMethod(bezier, finn_sel_registerName("bezierPathWithOvalInRect:"),
                                      to_imp(&nsbezierpath_oval));
            finn_class_addMethod(bezier, finn_sel_registerName("lineWidth"), to_imp(&nsbezierpath_lineWidth));
            finn_class_addMethod(bezier, finn_sel_registerName("setLineWidth:"), to_imp(&nsbezierpath_setLineWidth));
            finn_class_addMethod(bezier, finn_sel_registerName("bounds"),
                                 to_imp(&nsbezierpath_bounds));
            finn_class_addMethod(bezier, finn_sel_registerName("fill"),
                                 to_imp(&nsbezierpath_fill));
            finn_class_addMethod(bezier, finn_sel_registerName("stroke"),
                                 to_imp(&nsbezierpath_stroke));
            finn_class_addMethod(bezier, finn_sel_registerName("CGPath"),
                                 to_imp(&nsbezierpath_cgpath));
        }
    }
    {
        ObjcClass* transaction = finn_objc_getClass("CATransaction");
        if (!transaction) {
            transaction = finn_objc_allocateClassPair(nsobj, "CATransaction", 0);
            finn_objc_registerClassPair(transaction);
        }
        if (transaction) {
            finn_class_addClassMethod(transaction, finn_sel_registerName("begin"),
                                      to_imp(&catransaction_begin));
            finn_class_addClassMethod(transaction, finn_sel_registerName("commit"),
                                      to_imp(&catransaction_commit));
            finn_class_addClassMethod(transaction, finn_sel_registerName("setDisableActions:"),
                                      to_imp(&catransaction_set_disable_actions));
            finn_class_addClassMethod(transaction, finn_sel_registerName("disableActions"),
                                      to_imp(&catransaction_disable_actions));
            finn_class_addClassMethod(transaction, finn_sel_registerName("setAnimationDuration:"),
                                      to_imp(&catransaction_set_animation_duration));
            finn_class_addClassMethod(transaction, finn_sel_registerName("animationDuration"),
                                      to_imp(&catransaction_animation_duration));
        }
    }
    {
        ObjcClass* screen = finn_objc_getClass("NSScreen");
        if (!screen) {
            screen = finn_objc_allocateClassPair(nsobj, "NSScreen", sizeof(NSScreenObj));
            finn_objc_registerClassPair(screen);
        }
        g_cls_nsscreen = screen;
        if (screen) {
            finn_class_addClassMethod(screen, finn_sel_registerName("mainScreen"),
                                      to_imp(&nsscreen_mainScreen));
            finn_class_addClassMethod(screen, finn_sel_registerName("screens"),
                                      to_imp(&nsscreen_screens));
            finn_class_addMethod(screen, finn_sel_registerName("frame"),
                                 to_imp(&nsscreen_frame));
            finn_class_addMethod(screen, finn_sel_registerName("visibleFrame"),
                                 to_imp(&nsscreen_visibleFrame));
            finn_class_addMethod(screen, finn_sel_registerName("backingScaleFactor"),
                                 to_imp(&nsscreen_backingScaleFactor));
        }
    }
    {
        ObjcClass* para = finn_objc_getClass("NSParagraphStyle");
        if (!para) {
            para = finn_objc_allocateClassPair(nsobj, "NSParagraphStyle",
                                               sizeof(NSParagraphStyleObj));
            finn_objc_registerClassPair(para);
        }
        auto add_getters = [](ObjcClass* cls) {
            finn_class_addMethod(cls, finn_sel_registerName("alignment"),
                                 to_imp(&nsparastyle_alignment));
            finn_class_addMethod(cls, finn_sel_registerName("lineSpacing"),
                                 to_imp(&nsparastyle_lineSpacing));
            finn_class_addMethod(cls, finn_sel_registerName("paragraphSpacing"),
                                 to_imp(&nsparastyle_paragraphSpacing));
            finn_class_addMethod(cls, finn_sel_registerName("headIndent"),
                                 to_imp(&nsparastyle_headIndent));
            finn_class_addMethod(cls, finn_sel_registerName("firstLineHeadIndent"),
                                 to_imp(&nsparastyle_firstLineHeadIndent));
            finn_class_addMethod(cls, finn_sel_registerName("tailIndent"),
                                 to_imp(&nsparastyle_tailIndent));
            finn_class_addMethod(cls, finn_sel_registerName("minimumLineHeight"),
                                 to_imp(&nsparastyle_minimumLineHeight));
            finn_class_addMethod(cls, finn_sel_registerName("maximumLineHeight"),
                                 to_imp(&nsparastyle_maximumLineHeight));
        };
        if (para) add_getters(para);
        ObjcClass* mutable_para = finn_objc_getClass("NSMutableParagraphStyle");
        if (!mutable_para && para) {
            mutable_para = finn_objc_allocateClassPair(para, "NSMutableParagraphStyle", 0);
            finn_objc_registerClassPair(mutable_para);
        }
        if (mutable_para) {
            add_getters(mutable_para);
            finn_class_addMethod(mutable_para, finn_sel_registerName("setAlignment:"),
                                 to_imp(&nsparastyle_setAlignment));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setLineSpacing:"),
                                 to_imp(&nsparastyle_setLineSpacing));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setParagraphSpacing:"),
                                 to_imp(&nsparastyle_setParagraphSpacing));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setHeadIndent:"),
                                 to_imp(&nsparastyle_setHeadIndent));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setFirstLineHeadIndent:"),
                                 to_imp(&nsparastyle_setFirstLineHeadIndent));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setTailIndent:"),
                                 to_imp(&nsparastyle_setTailIndent));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setMinimumLineHeight:"),
                                 to_imp(&nsparastyle_setMinimumLineHeight));
            finn_class_addMethod(mutable_para, finn_sel_registerName("setMaximumLineHeight:"),
                                 to_imp(&nsparastyle_setMaximumLineHeight));
        }
    }
    {
        ObjcClass* graphics_ctx = finn_objc_getClass("NSGraphicsContext");
        if (!graphics_ctx) {
            graphics_ctx = finn_objc_allocateClassPair(nsobj, "NSGraphicsContext", 0);
            finn_objc_registerClassPair(graphics_ctx);
        }
        if (graphics_ctx) {
            finn_class_addClassMethod(graphics_ctx, finn_sel_registerName("currentContext"),
                                      to_imp(&nsgraphicscontext_currentContext));
            finn_class_addClassMethod(graphics_ctx, finn_sel_registerName("saveGraphicsState"),
                                      to_imp(&nsgraphicscontext_state));
            finn_class_addClassMethod(graphics_ctx, finn_sel_registerName("restoreGraphicsState"),
                                      to_imp(&nsgraphicscontext_state));
            finn_class_addMethod(graphics_ctx, finn_sel_registerName("setCompositingOperation:"),
                                 to_imp(&nsgraphicscontext_composite));
        }
    }

    // NSLayoutAnchor + EKEventStore
    if (!finn_objc_getClass("NSLayoutAnchor")) {
        g_cls_nslayoutanchor = finn_objc_allocateClassPair(
            nsobj, "NSLayoutAnchor", sizeof(NSLayoutAnchorObj));
        g_cls_nslayoutanchor->cpp_destructor = &nslayoutanchor_dtor;
        finn_class_addMethod(g_cls_nslayoutanchor, finn_sel_registerName("constraintEqualToConstant:"),
                             to_imp(&nslayoutanchor_equalToConstant));
        finn_class_addMethod(g_cls_nslayoutanchor, finn_sel_registerName("constraintGreaterThanOrEqualToConstant:"),
                             to_imp(&nslayoutanchor_minimum));
        finn_class_addMethod(g_cls_nslayoutanchor, finn_sel_registerName("constraintLessThanOrEqualToConstant:"),
                             to_imp(&nslayoutanchor_maximum));
        finn_class_addMethod(g_cls_nslayoutanchor,
                             finn_sel_registerName("constraintEqualToAnchor:"),
                             to_imp(&nslayoutanchor_constraintEqual));
        finn_class_addMethod(g_cls_nslayoutanchor,
                             finn_sel_registerName("constraintEqualToAnchor:constant:"),
                             to_imp(&nslayoutanchor_constraintEqualConstant));
        finn_class_addMethod(g_cls_nslayoutanchor,
                             finn_sel_registerName("constraintLessThanOrEqualToAnchor:constant:"),
                             to_imp(&nslayoutanchor_constraintLess));
        finn_class_addMethod(g_cls_nslayoutanchor,
                             finn_sel_registerName("constraintGreaterThanOrEqualToAnchor:constant:"),
                             to_imp(&nslayoutanchor_constraintGreater));
        finn_objc_registerClassPair(g_cls_nslayoutanchor);
    } else {
        g_cls_nslayoutanchor = finn_objc_getClass("NSLayoutAnchor");
    }
    {
        ObjcClass* ek_store = finn_objc_getClass("EKEventStore");
        if (!ek_store) {
            ek_store = finn_objc_allocateClassPair(nsobj, "EKEventStore", 0);
            finn_objc_registerClassPair(ek_store);
        }
        if (ek_store) {
            finn_class_addMethod(ek_store, finn_sel_registerName("init"),
                                 to_imp(&ek_store_init));
            finn_class_addMethod(ek_store,
                                 finn_sel_registerName("requestFullAccessToEventsWithCompletion:"),
                                 to_imp(&ek_requestFullAccess));
            finn_class_addMethod(ek_store,
                                 finn_sel_registerName("requestAccessToEntityType:completion:"),
                                 to_imp(&ek_requestAccess));
            finn_class_addMethod(ek_store, finn_sel_registerName("calendars"),
                                 to_imp(&ek_calendars));
            finn_class_addMethod(ek_store, finn_sel_registerName("eventsMatchingPredicate:"),
                                 to_imp(&ek_eventsMatchingPredicate));
            finn_class_addMethod(ek_store, finn_sel_registerName("eventWithIdentifier:"),
                                 to_imp(&ek_eventWithIdentifier));
            finn_class_addMethod(ek_store, finn_sel_registerName("reset"),
                                 to_imp(&ek_store_reset));
            finn_class_addMethod(ek_store, finn_sel_registerName("calendarsForEntityType:"),
                                 to_imp(&ek_calendars_for_entity_type));
            finn_class_addMethod(ek_store,
                                 finn_sel_registerName("predicateForEventsWithStartDate:endDate:calendars:"),
                                 to_imp(&ek_predicate_for_events));
            if (!finn_objc_getClass("NSPredicate")) {
                g_cls_nspredicate = finn_objc_allocateClassPair(nsobj, "NSPredicate",
                                                               sizeof(EKPredicateObj));
                g_cls_nspredicate->cpp_destructor = &ek_predicate_dtor;
                finn_objc_registerClassPair(g_cls_nspredicate);
            } else {
                g_cls_nspredicate = finn_objc_getClass("NSPredicate");
            }
            finn_class_addClassMethod(ek_store,
                                      finn_sel_registerName("authorizationStatusForEntityType:"),
                                      to_imp(&ek_authorizationStatusForEntityType));
        }
    }
    {
        ObjcClass* anim_ctx = finn_objc_getClass("NSAnimationContext");
        if (!anim_ctx) {
            anim_ctx = finn_objc_allocateClassPair(nsobj, "NSAnimationContext",
                                                  sizeof(NSAnimationContextObj));
            finn_objc_registerClassPair(anim_ctx);
        }
        g_cls_nsanimationcontext = anim_ctx;
        if (anim_ctx) {
            anim_ctx->instance_size = std::max(anim_ctx->instance_size, sizeof(NSAnimationContextObj));
            anim_ctx->cpp_destructor = &nsanimationcontext_dtor;
            for (auto* cls : {g_cls_nsview, g_cls_nswindow, g_cls_nslayoutconstraint})
                finn_class_addMethod(cls, finn_sel_registerName("animator"), to_imp(&immediate_animator));
            finn_class_addClassMethod(anim_ctx, finn_sel_registerName("runAnimationGroup:"),
                                      to_imp(&nsanimationcontext_group));
            finn_class_addClassMethod(anim_ctx,
                                      finn_sel_registerName("runAnimationGroup:completionHandler:"),
                                      to_imp(&nsanimationcontext_runAnimationGroup));
            finn_class_addClassMethod(anim_ctx, finn_sel_registerName("currentContext"),
                                      to_imp(&nsanimationcontext_currentContext));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("setDuration:"),
                                 to_imp(&nsanimationcontext_setDuration));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("duration"),
                                 to_imp(&nsanimationcontext_duration));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("setTimingFunction:"),
                                 to_imp(&nsanimationcontext_setTimingFunction));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("timingFunction"),
                                 to_imp(&nsanimationcontext_timingFunction));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("setGroupingBehavior:"),
                                 to_imp(&nsanimationcontext_setGroupingBehavior));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("groupingBehavior"),
                                 to_imp(&nsanimationcontext_groupingBehavior));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("setAllowsImplicitAnimation:"),
                                 to_imp(&nsanimationcontext_setAllowsImplicitAnimation));
            finn_class_addMethod(anim_ctx, finn_sel_registerName("allowsImplicitAnimation"),
                                 to_imp(&nsanimationcontext_allowsImplicitAnimation));
        }
    }

    // NSMenu & NSMenuItem
    g_cls_nsmenu = finn_objc_allocateClassPair(nsobj, "NSMenu", sizeof(NSMenuObj));
    g_cls_nsmenu->cpp_destructor = &nsmenu_dtor;
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("init"), to_imp(&nsmenu_init));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("initWithTitle:"), to_imp(&nsmenu_initWithTitle));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("setTitle:"), to_imp(&nsmenu_setTitle));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("title"), to_imp(&nsmenu_title));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("setDelegate:"),
                         to_imp(&nsmenu_setDelegate));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("delegate"),
                         to_imp(&nsmenu_delegate));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("addItem:"), to_imp(&nsmenu_addItem));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("addItemWithTitle:action:keyEquivalent:"), to_imp(&nsmenu_addItemWithTitleActionKey));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("insertItem:atIndex:"),
                         to_imp(&nsmenu_insertItem));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("insertItemWithTitle:action:keyEquivalent:atIndex:"),
                         to_imp(&nsmenu_insertWithTitle));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("numberOfItems"), to_imp(&nsmenu_numberOfItems));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("itemAtIndex:"), to_imp(&nsmenu_itemAtIndex));
    finn_class_addMethod(g_cls_nsmenu, finn_sel_registerName("itemArray"), to_imp(&nsmenu_itemArray));
    finn_class_addMethod(g_cls_nsmenu,
                         finn_sel_registerName("popUpMenuPositioningItem:atLocation:inView:"),
                         to_imp(&nsmenu_popUpMenuPositioningItemAtLocationInView));
    finn_class_addClassMethod(g_cls_nsmenu,
                              finn_sel_registerName("popUpContextMenu:withEvent:forView:"),
                              to_imp(&nsmenu_popUpContextMenuWithEventForView));
    finn_objc_registerClassPair(g_cls_nsmenu);

    g_cls_nsmenuitem = finn_objc_allocateClassPair(nsobj, "NSMenuItem", sizeof(NSMenuItemObj));
    g_cls_nsmenuitem->cpp_destructor = &nsmenuitem_dtor;
    finn_class_addClassMethod(g_cls_nsmenuitem, finn_sel_registerName("separatorItem"), to_imp(&nsmenuitem_separatorItem));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("init"), to_imp(&nsmenuitem_init));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("initWithTitle:action:keyEquivalent:"), to_imp(&nsmenuitem_initWithTitle));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("setTitle:"), to_imp(&nsmenuitem_setTitle));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("title"), to_imp(&nsmenuitem_title));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("setTarget:"), to_imp(&nsmenuitem_setTarget));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("target"), to_imp(&nsmenuitem_target));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("setAction:"), to_imp(&nsmenuitem_setAction));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("action"), to_imp(&nsmenuitem_action));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("setSubmenu:"), to_imp(&nsmenuitem_setSubmenu));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("submenu"), to_imp(&nsmenuitem_submenu));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("keyEquivalent"), to_imp(&nsmenuitem_keyEquivalent));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("setEnabled:"), to_imp(&nsmenuitem_setEnabled));
    finn_class_addMethod(g_cls_nsmenuitem, finn_sel_registerName("isEnabled"), to_imp(&nsmenuitem_isEnabled));
    register_menu_controls();
    register_segments();
    finn_objc_registerClassPair(g_cls_nsmenuitem);

    register_input_panels(nsobj);

    // NSAlert
    g_cls_nsalert = finn_objc_allocateClassPair(nsobj, "NSAlert", sizeof(NSAlertObj));
    g_cls_nsalert->cpp_destructor = &nsalert_dtor;
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("messageText"), to_imp(&nsalert_messageText));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("informativeText"), to_imp(&nsalert_informativeText));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("setMessageText:"), to_imp(&nsalert_setMessageText));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("setInformativeText:"), to_imp(&nsalert_setInformativeText));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("setIcon:"), to_imp(&nsalert_setIcon));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("setShowsHelp:"), to_imp(&nsalert_setShowsHelp));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("setDelegate:"), to_imp(&nsalert_setDelegate));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("addButtonWithTitle:"), to_imp(&nsalert_addButtonWithTitle));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("buttons"), to_imp(&nsalert_buttons));
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("runModal"), to_imp(&nsalert_runModal));
#ifdef FINN_DARWIN_QT6
    finn_class_addMethod(g_cls_nsalert, finn_sel_registerName("beginSheetModalForWindow:completionHandler:"),
                         to_imp(&nsalert_beginSheet));
#endif
    finn_objc_registerClassPair(g_cls_nsalert);

    // NSSavePanel & NSOpenPanel
    g_cls_nssavepanel = finn_objc_allocateClassPair(nsobj, "NSSavePanel", sizeof(NSSavePanelObj));
    g_cls_nssavepanel->cpp_destructor = &nssavepanel_dtor;
    finn_class_addClassMethod(g_cls_nssavepanel, finn_sel_registerName("savePanel"), to_imp(&nssavepanel_savePanel));
    finn_class_addMethod(g_cls_nssavepanel, finn_sel_registerName("setTitle:"), to_imp(&nssavepanel_setTitle));
    finn_class_addMethod(g_cls_nssavepanel, finn_sel_registerName("setNameFieldStringValue:"), to_imp(&nssavepanel_setNameField));
    finn_class_addMethod(g_cls_nssavepanel, finn_sel_registerName("setDirectoryURL:"), to_imp(&nssavepanel_setDirURL));
    finn_class_addMethod(g_cls_nssavepanel, finn_sel_registerName("runModal"), to_imp(&nssavepanel_runModal));
    finn_class_addMethod(g_cls_nssavepanel, finn_sel_registerName("URL"), to_imp(&nssavepanel_URL));
    finn_objc_registerClassPair(g_cls_nssavepanel);

    g_cls_nsopenpanel = finn_objc_allocateClassPair(g_cls_nssavepanel, "NSOpenPanel");
    g_cls_nsopenpanel->cpp_destructor = &nssavepanel_dtor;
    finn_class_addClassMethod(g_cls_nsopenpanel, finn_sel_registerName("openPanel"), to_imp(&nsopenpanel_openPanel));
    finn_class_addMethod(g_cls_nsopenpanel, finn_sel_registerName("setCanChooseFiles:"), to_imp(&nsopenpanel_setCanChooseFiles));
    finn_class_addMethod(g_cls_nsopenpanel, finn_sel_registerName("setCanChooseDirectories:"), to_imp(&nsopenpanel_setCanChooseDirs));
    finn_class_addMethod(g_cls_nsopenpanel, finn_sel_registerName("setAllowsMultipleSelection:"), to_imp(&nsopenpanel_setAllowsMultiple));
    finn_class_addMethod(g_cls_nsopenpanel, finn_sel_registerName("runModal"), to_imp(&nsopenpanel_runModal));
    finn_class_addMethod(g_cls_nsopenpanel, finn_sel_registerName("URLs"), to_imp(&nsopenpanel_URLs));
    finn_objc_registerClassPair(g_cls_nsopenpanel);

    // NSPasteboard
    g_cls_nspasteboard = finn_objc_allocateClassPair(nsobj, "NSPasteboard", sizeof(NSPasteboardObj));
    g_cls_nspasteboard->cpp_destructor = &nspasteboard_dtor;
    finn_class_addClassMethod(g_cls_nspasteboard, finn_sel_registerName("generalPasteboard"), to_imp(&nspasteboard_general));
    finn_class_addMethod(g_cls_nspasteboard, finn_sel_registerName("clearContents"), to_imp(&nspasteboard_clearContents));
    finn_class_addMethod(g_cls_nspasteboard, finn_sel_registerName("setString:forType:"), to_imp(&nspasteboard_setStringForType));
    finn_class_addMethod(g_cls_nspasteboard, finn_sel_registerName("stringForType:"), to_imp(&nspasteboard_stringForType));
    finn_objc_registerClassPair(g_cls_nspasteboard);

    // NSWorkspace
    g_cls_nsworkspace = finn_objc_allocateClassPair(nsobj, "NSWorkspace");
    finn_class_addClassMethod(g_cls_nsworkspace, finn_sel_registerName("sharedWorkspace"), to_imp(&nsworkspace_shared));
    finn_class_addMethod(g_cls_nsworkspace, finn_sel_registerName("openURL:"), to_imp(&nsworkspace_openURL));
    finn_objc_registerClassPair(g_cls_nsworkspace);

    // NSColor & NSFont
    g_cls_nscolor = finn_objc_allocateClassPair(nsobj, "NSColor", sizeof(NSColorObj));
    g_cls_nscolor->cpp_destructor = [](ObjcId value) {
        delete reinterpret_cast<NSColorObj*>(value)->name;
    };
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("colorNamed:"), to_imp(&nscolor_named));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("colorWithRed:green:blue:alpha:"), to_imp(&nscolor_rgba));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("controlAccentColor"),
                              to_imp(&nscolor_controlAccentColor));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("systemBlueColor"),
                              to_imp(&nscolor_controlAccentColor));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("windowBackgroundColor"),
                              to_imp(&nscolor_windowBackground));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("secondarySystemFillColor"),
                              to_imp(&nscolor_secondarySystemFill));
    finn_class_addMethod(g_cls_nscolor, finn_sel_registerName("setStroke"), to_imp(&nscolor_set));
    finn_class_addMethod(g_cls_nscolor, finn_sel_registerName("setFill"), to_imp(&nscolor_set));
    finn_class_addMethod(g_cls_nscolor, finn_sel_registerName("set"), to_imp(&nscolor_set));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("colorWithWhite:alpha:"),
                              to_imp(&nscolor_white_alpha));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("labelColor"),
                              to_imp(&nscolor_labelColor));
    for (const auto* name : {"secondaryLabelColor", "tertiaryLabelColor"})
        finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName(name), to_imp(&nscolor_labelColor));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("colorWithName:dynamicProvider:"),
                              to_imp(&nscolor_colorWithName_dynamicProvider));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("whiteColor"), to_imp(&nscolor_white));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("blackColor"), to_imp(&nscolor_black));
    finn_class_addClassMethod(g_cls_nscolor, finn_sel_registerName("clearColor"), to_imp(&nscolor_clear));
    finn_objc_registerClassPair(g_cls_nscolor);

    g_cls_nsfont = finn_objc_allocateClassPair(nsobj, "NSFont", sizeof(NSFontObj));
    g_cls_nsfont->cpp_destructor = &nsfont_dtor;
    finn_class_addClassMethod(g_cls_nsfont, finn_sel_registerName("systemFontOfSize:"), to_imp(&nsfont_system));
    finn_class_addClassMethod(g_cls_nsfont, finn_sel_registerName("systemFontSize"), to_imp(&nsfont_system_size));
    finn_class_addClassMethod(g_cls_nsfont, finn_sel_registerName("fontWithName:size:"), to_imp(&nsfont_named));
    finn_class_addClassMethod(g_cls_nsfont, finn_sel_registerName("systemFontOfSize:weight:"),
                              to_imp(&nsfont_system_weight));
    finn_class_addClassMethod(g_cls_nsfont, finn_sel_registerName("boldSystemFontOfSize:"),
        to_imp(+[](ObjcId s, ObjcSel cmd, double size) { return nsfont_system_weight(s, cmd, size, 0.4); }));
    finn_class_addMethod(g_cls_nsfont, finn_sel_registerName("pointSize"),
        to_imp(+[](ObjcId s, ObjcSel) { return reinterpret_cast<NSFontObj*>(s)->size; }), "d@:");
#ifdef FINN_DARWIN_QT6
    finn_class_addMethod(g_cls_nsfont, finn_sel_registerName("capHeight"), to_imp(+[](ObjcId s, ObjcSel) {
        return QFontMetricsF(drawing_font(s)).capHeight();
    }), "d@:");
    finn_class_addMethod(g_cls_nsfont, finn_sel_registerName("descender"), to_imp(+[](ObjcId s, ObjcSel) {
        return -QFontMetricsF(drawing_font(s)).descent();
    }), "d@:");
#endif
    finn_objc_registerClassPair(g_cls_nsfont);

    // NSImage
    g_cls_nsimage = finn_objc_allocateClassPair(nsobj, "NSImage", sizeof(NSImageObj));
    g_cls_nsimage->cpp_destructor = &nsimage_dtor;
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("copy"), to_imp(&nsimage_copy));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("copyWithZone:"),
        to_imp(+[](ObjcId s, ObjcSel cmd, void*) { return nsimage_copy(s, cmd); }));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("accessibilityDescription"),
        to_imp(+[](ObjcId s, ObjcSel) { return reinterpret_cast<NSImageObj*>(s)->description; }));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("setAccessibilityDescription:"),
        to_imp(+[](ObjcId s, ObjcSel, ObjcId text) {
            nsview_set_owned_id(&reinterpret_cast<NSImageObj*>(s)->description, text);
        }));
    finn_class_addClassMethod(g_cls_nsimage, finn_sel_registerName("imageNamed:"), to_imp(&nsimage_imageNamed));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("setName:"), to_imp(&nsimage_setName));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("name"), to_imp(&nsimage_name));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("setTemplate:"),
                         to_imp(&nsimage_setTemplate));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("isTemplate"),
                         to_imp(&nsimage_isTemplate));
    finn_class_addClassMethod(g_cls_nsimage,
                              finn_sel_registerName("imageWithSize:flipped:drawingHandler:"),
                              to_imp(&nsimage_imageWithSize_flipped_drawingHandler));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("initWithContentsOfFile:"), to_imp(&nsimage_initWithContentsOfFile));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("initWithSize:"), to_imp(&nsimage_initWithSize));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("size"), to_imp(&nsimage_size));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("drawInRect:"), to_imp(&nsimage_drawInRect));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("setSize:"), to_imp(&nsimage_setSize));
    finn_class_addMethod(g_cls_nsimage, finn_sel_registerName("isValid"), to_imp(&nsimage_isValid));
    finn_objc_registerClassPair(g_cls_nsimage);

    // NSTimer
    g_cls_nstimer = finn_objc_allocateClassPair(nsobj, "NSTimer", sizeof(NSTimerObj));
    g_cls_nstimer->cpp_destructor = &nstimer_dtor;
    finn_class_addClassMethod(g_cls_nstimer,
                              finn_sel_registerName("scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:"),
                              to_imp(&nstimer_scheduledTimer));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("invalidate"), to_imp(&nstimer_invalidate));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("initWithTimeInterval:target:selector:userInfo:repeats:"),
                         to_imp(&nstimer_init_with_time_interval));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("initWithFireDate:interval:target:selector:userInfo:repeats:"),
                         to_imp(&nstimer_init_with_fire_date));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("isValid"), to_imp(&nstimer_isValid));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("fire"), to_imp(&nstimer_fire));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("fireDate"), to_imp(&nstimer_fireDate));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("setFireDate:"), to_imp(&nstimer_setFireDate));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("userInfo"), to_imp(&nstimer_userInfo));
    finn_class_addMethod(g_cls_nstimer, finn_sel_registerName("timeInterval"), to_imp(&nstimer_timeInterval));
    finn_objc_registerClassPair(g_cls_nstimer);

    g_pasteboard_type_string = nsstring_from_utf8("public.utf8-plain-text");
    g_app_launched = nsstring_from_utf8("NSApplicationDidFinishLaunchingNotification");
    g_window_will_close = nsstring_from_utf8("NSWindowWillCloseNotification");
    g_control_text_changed = nsstring_from_utf8("NSControlTextDidChangeNotification");
    g_text_changed = nsstring_from_utf8("NSTextDidChangeNotification");
}

void register_appkit_symbols(std::unordered_map<std::string, void*>* table) {
    (*table)["_NSApplicationMain"] = to_ptr(&shim_NSApplicationMain);
    (*table)["_NSApp"] = &g_shared_app;
    (*table)["_NSPasteboardTypeString"] = &g_pasteboard_type_string;
    (*table)["_NSApplicationDidFinishLaunchingNotification"] = &g_app_launched;
    (*table)["_NSWindowWillCloseNotification"] = &g_window_will_close;
    (*table)["_NSControlTextDidChangeNotification"] = &g_control_text_changed;
    (*table)["_NSTextDidChangeNotification"] = &g_text_changed;
    if (g_cls_nswindowcontroller) {
        (*table)["_OBJC_CLASS_$_NSWindowController"] = g_cls_nswindowcontroller;
        (*table)["_OBJC_METACLASS_$_NSWindowController"] = g_cls_nswindowcontroller->isa;
    }
    if (g_cls_nsviewcontroller) {
        (*table)["_OBJC_CLASS_$_NSViewController"] = g_cls_nsviewcontroller;
        (*table)["_OBJC_METACLASS_$_NSViewController"] = g_cls_nsviewcontroller->isa;
    }
}

}  // namespace finn::darwin
