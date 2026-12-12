// Clean-room AppKit + CoreGraphics bridge for finn-darwin.
// When compiled with FINN_DARWIN_QT6 (on FinnOS Linux), backs NSApplication,
// NSWindow, NSView, NSButton, NSTextField, NSTextView, NSMenu, NSAlert, and
// NSTimer directly with native Qt6/Wayland widgets. When compiled headless,
// registers the AppKit classes honestly and reports GUI unavailable on run().

#ifndef FINN_DARWIN_APPKIT_BRIDGE_HPP
#define FINN_DARWIN_APPKIT_BRIDGE_HPP

#include <functional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace finn::darwin {

// Returns true when this binary was built with the live Qt6/Wayland AppKit backend.
bool appkit_qt_backend_available();
// Wait for delivery, or return false if there is no active application loop.
bool darwin_run_on_main_sync(std::function<void()> action);
void darwin_fill_rect(double x, double y, double width, double height, unsigned operation);
struct ObjcObject;
enum class BindingState { Active, Unavailable, Removed };
bool darwin_apply_control_binding(ObjcObject* obj, std::string_view name, ObjcObject* value, BindingState state);
void darwin_draw_text(const std::string& text, double x, double y, double width, double height,
                      ObjcObject* font, ObjcObject* color, ObjcObject* paragraph);
bool darwin_measure_text(const std::string& text, ObjcObject* font, double& width, double& height);

// Registers AppKit & CoreGraphics Objective-C classes and C entrypoints.
void init_appkit(int argc, char** argv);
void register_appkit_symbols(std::unordered_map<std::string, void*>* table);

// macOS global menu bar (screen-top bar rendered by finn-shell).
// darwin_serialize_main_menu() returns the wire-format tree (empty when
// the app has no main menu); darwin_publish_macos_menu_bar() writes it to
// the per-pid state file (coalesced: unchanged trees are not rewritten);
// darwin_dispatch_macos_menu_action() invokes the item at a dotted path.
bool darwin_publish_macos_menu_bar();
void darwin_unpublish_macos_menu_bar();
bool darwin_dispatch_macos_menu_action(const std::string& path);
std::string darwin_serialize_main_menu();

// Screen-top global menu bar mode (false = legacy per-window QMenuBar).
bool darwin_macos_menu_bar_global();

// Starts an NSTimer created with an unscheduled init (NSRunLoop addTimer:).
void darwin_timer_schedule(void* timer);

// NSStatusItem menus: the workspace-shims TU registers items as apps create
// them; the bridge publishes their popup menus in the same top bar (right
// side) and dispatches picks by (status index, dotted path).
void darwin_register_status_item(void* item, void* menu, const std::string& title);
bool darwin_publish_macos_status_menus();
void darwin_unpublish_macos_status_menus();
bool darwin_dispatch_macos_status_menu_action(int status_index, const std::string& path);
std::string darwin_serialize_status_menus();
bool darwin_dispatch_macos_popup_menu_action(const std::string& path);
std::string darwin_serialize_popup_menu();

// Implemented in workspace_shims.cpp next to the StatusItem ivar layout:
// the button's current title (apps often set it on the button directly).
std::string darwin_status_item_button_title(void* item);

// Status images can supply a local path or a small in-memory bitmap.
bool darwin_status_item_button_image(void* item, std::string* source);
bool darwin_status_image_source(void* image, std::string* source);

}  // namespace finn::darwin

#endif
