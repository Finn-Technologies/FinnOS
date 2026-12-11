#include "darwin/appkit_toolbar.hpp"

#include "darwin/compat_symbols.hpp"
#include "darwin/foundation.hpp"

#include <bit>
#include <cstdio>

namespace finn::darwin {
namespace {

struct Toolbar {
    ObjcObject base;
    ObjcId identifier, delegate, selected, items, selectable, window;
};

struct Item {
    ObjcObject base;
    ObjcId identifier, label, image, target, toolbar;
    ObjcSel action;
    std::intptr_t tag;
    bool disabled;
};

Toolbar* bar(ObjcId s) { return reinterpret_cast<Toolbar*>(s); }
Item* item(ObjcId s) { return reinterpret_cast<Item*>(s); }

void replace(ObjcId& slot, ObjcId value) {
    auto previous = slot;
    slot = finn_objc_retain(value);
    finn_objc_release(previous);
}

void refresh(ObjcId owner) {
    if (owner && bar(owner)->window) refresh_window_toolbar(bar(owner)->window);
}

ObjcId array() {
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSMutableArray")), "new");
}

std::size_t count(ObjcId entries) { return objc_send_name<std::size_t>(entries, "count"); }
ObjcId at(ObjcId entries, std::size_t i) { return objc_send_name<ObjcId>(entries, "objectAtIndex:", i); }

bool selectable(ObjcId owner, ObjcId entry) {
    return objc_send_name<signed char>(bar(owner)->selectable, "containsObject:", item(entry)->identifier);
}

bool enabled(ObjcId entry) {
    const auto* i = item(entry);
    return !i->disabled && i->target && i->action && finn_objc_respondsToSelector(i->target, i->action);
}

void select(ObjcId self, ObjcSel, ObjcId id) {
    replace(bar(self)->selected, id);
    refresh(self);
}

void clear_items(Toolbar* t) {
    for (std::size_t i = 0, n = count(t->items); i < n; ++i)
        compat_weak_store(&item(at(t->items, i))->toolbar, nullptr);
    replace(t->items, nullptr);
    replace(t->selectable, nullptr);
}

void populate(ObjcId self) {
    Toolbar* t = bar(self);
    // Delegates can install the toolbar before their identifiers exist.
    // Ask when the window attaches, and let the delegate query items while building.
    if (t->items) return;
    t->items = array();
    auto* delegate = t->delegate;
    const auto defaults = finn_sel_registerName("toolbarDefaultItemIdentifiers:");
    const auto choices = finn_sel_registerName("toolbarSelectableItemIdentifiers:");
    const auto make = finn_sel_registerName("toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:");
    if (!finn_objc_respondsToSelector(delegate, defaults) || !finn_objc_respondsToSelector(delegate, make)) return;
    if (finn_objc_respondsToSelector(delegate, choices))
        replace(t->selectable, objc_send<ObjcId>(delegate, choices, self));
    auto identifiers = objc_send<ObjcId>(delegate, defaults, self);
    for (std::size_t i = 0, n = count(identifiers); i < n && i < 512; ++i) {
        auto id = at(identifiers, i);
        auto entry = objc_send<ObjcId>(delegate, make, self, id, static_cast<signed char>(1));
        if (!finn_objc_isKindOfClass(entry, finn_objc_getClass("NSToolbarItem"))) continue;
        objc_send_name<void>(t->items, "addObject:", entry);
        compat_weak_store(&item(entry)->toolbar, self);
    }
}

void set_delegate(ObjcId self, ObjcSel, ObjcId value) {
    auto* t = bar(self);
    if (t->delegate == value) return;
    compat_weak_store(&t->delegate, value);
    clear_items(t);
    if (t->window) {
        populate(self);
        refresh(self);
    }
}

ObjcId visible(ObjcId self, ObjcSel) {
    auto* t = bar(self);
    if (!t->window || !t->items) return nullptr;
    auto shown = array();
    for (std::size_t i = 0, n = count(t->items); i < n; ++i) {
        if (window_toolbar_item_visible(t->window, i))
            objc_send_name<void>(shown, "addObject:", at(t->items, i));
    }
    return finn_objc_autorelease(shown);
}

}  // namespace

void attach_toolbar(ObjcId owner, ObjcId window) {
    if (!owner) return;
    compat_weak_store(&bar(owner)->window, window);
    if (window) populate(owner);
}

std::vector<ToolbarEntry> toolbar_entries(ObjcId owner) {
    std::vector<ToolbarEntry> entries;
    if (!owner) return entries;
    auto* t = bar(owner);
    for (std::size_t i = 0, n = count(t->items); i < n; ++i) {
        auto obj = at(t->items, i);
        auto* entry = item(obj);
        const bool choice = selectable(owner, obj);
        auto label = nsstring_to_utf8(entry->label ? entry->label : entry->identifier);
        const bool selected = choice &&
            objc_send_name<signed char>(entry->identifier, "isEqual:", t->selected);
        entries.push_back({label, entry->image, enabled(obj), choice, selected});
    }
    return entries;
}

bool activate_toolbar_item(ObjcId owner, std::size_t index) {
    if (!owner || index >= count(bar(owner)->items)) return false;
    auto obj = at(bar(owner)->items, index);
    if (!enabled(obj)) return false;
    // The callback can replace the toolbar or close its window.
    finn_objc_retain(obj);
    if (selectable(owner, obj)) select(owner, nullptr, item(obj)->identifier);
    objc_send<void>(item(obj)->target, item(obj)->action, obj);
    finn_objc_release(obj);
    return true;
}

void register_toolbar_classes(ObjcClass* object) {
    auto add = [](ObjcClass* cls, const char* name, auto method) {
        finn_class_addMethod(cls, finn_sel_registerName(name), std::bit_cast<ObjcImp>(method));
    };
    auto* tb = finn_objc_allocateClassPair(object, "NSToolbar", sizeof(Toolbar));
    tb->cpp_destructor = [](ObjcId s) {
        auto* t = bar(s);
        compat_weak_store(&t->delegate, nullptr);
        compat_weak_store(&t->window, nullptr);
        clear_items(t);
        finn_objc_release(t->identifier);
        finn_objc_release(t->selected);
    };
    add(tb, "initWithIdentifier:", +[](ObjcId s, ObjcSel, ObjcId id) {
        replace(bar(s)->identifier, id);
        return s;
    });
    add(tb, "identifier", +[](ObjcId s, ObjcSel) { return bar(s)->identifier; });
    add(tb, "delegate", +[](ObjcId s, ObjcSel) { return bar(s)->delegate; });
    add(tb, "setDelegate:", &set_delegate);
    add(tb, "items", +[](ObjcId s, ObjcSel) { return bar(s)->items; });
    add(tb, "visibleItems", &visible);
    add(tb, "setSelectedItemIdentifier:", &select);
    add(tb, "selectedItemIdentifier", +[](ObjcId s, ObjcSel) { return bar(s)->selected; });
    add(tb, "allowsUserCustomization", +[](ObjcId, ObjcSel) -> signed char { return 0; });
    add(tb, "setAllowsUserCustomization:", +[](ObjcId, ObjcSel, signed char value) {
        if (value) std::fprintf(stderr, "finn-darwin: toolbar customization is unavailable\n");
    });
    finn_objc_registerClassPair(tb);

    auto* ti = finn_objc_allocateClassPair(object, "NSToolbarItem", sizeof(Item));
    ti->cpp_destructor = [](ObjcId s) {
        auto* i = item(s);
        compat_weak_store(&i->target, nullptr);
        compat_weak_store(&i->toolbar, nullptr);
        finn_objc_release(i->identifier);
        finn_objc_release(i->label);
        finn_objc_release(i->image);
    };
    add(ti, "initWithItemIdentifier:", +[](ObjcId s, ObjcSel, ObjcId id) {
        replace(item(s)->identifier, id);
        return s;
    });
    add(ti, "itemIdentifier", +[](ObjcId s, ObjcSel) { return item(s)->identifier; });
    add(ti, "toolbar", +[](ObjcId s, ObjcSel) { return item(s)->toolbar; });
    add(ti, "label", +[](ObjcId s, ObjcSel) { return item(s)->label; });
    add(ti, "setLabel:", +[](ObjcId s, ObjcSel, ObjcId value) {
        replace(item(s)->label, value);
        refresh(item(s)->toolbar);
    });
    add(ti, "image", +[](ObjcId s, ObjcSel) { return item(s)->image; });
    add(ti, "setImage:", +[](ObjcId s, ObjcSel, ObjcId value) {
        replace(item(s)->image, value);
        refresh(item(s)->toolbar);
    });
    add(ti, "target", +[](ObjcId s, ObjcSel) { return item(s)->target; });
    add(ti, "setTarget:", +[](ObjcId s, ObjcSel, ObjcId value) {
        compat_weak_store(&item(s)->target, value);
        refresh(item(s)->toolbar);
    });
    add(ti, "action", +[](ObjcId s, ObjcSel) { return item(s)->action; });
    add(ti, "setAction:", +[](ObjcId s, ObjcSel, ObjcSel value) {
        item(s)->action = value;
        refresh(item(s)->toolbar);
    });
    add(ti, "tag", +[](ObjcId s, ObjcSel) { return item(s)->tag; });
    add(ti, "setTag:", +[](ObjcId s, ObjcSel, std::intptr_t value) { item(s)->tag = value; });
    add(ti, "isEnabled", +[](ObjcId s, ObjcSel) -> signed char { return !item(s)->disabled; });
    add(ti, "setEnabled:", +[](ObjcId s, ObjcSel, signed char value) {
        item(s)->disabled = !value;
        refresh(item(s)->toolbar);
    });
    finn_objc_registerClassPair(ti);
}

}  // namespace finn::darwin
