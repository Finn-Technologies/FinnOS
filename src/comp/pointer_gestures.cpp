// zwp_pointer_gestures_v1 implementation over raw libwayland-server.
// See pointer_gestures.hpp for why this exists.

#include "comp/pointer_gestures.hpp"

#include "finn-pointer-gestures-v1-protocol.h"

#include <wayland-server-core.h>

#include <algorithm>
#include <vector>

namespace finn::comp {
namespace {

struct GestureEntry {
    PointerGesturesManager::Impl* impl = nullptr;
    wl_resource* object = nullptr;
    wl_client* client = nullptr;
};

}  // namespace

struct PointerGesturesManager::Impl {
    std::vector<GestureEntry*> pinch_entries;
    std::vector<GestureEntry*> swipe_entries;
    std::vector<GestureEntry*> hold_entries;
    wl_resource* active_pinch_surface = nullptr;
};

namespace {

void remove_entry(std::vector<GestureEntry*>& list, GestureEntry* entry) {
    std::erase(list, entry);
    delete entry;
}

void on_pinch_destroy(wl_resource* resource) {
    auto* entry = static_cast<GestureEntry*>(wl_resource_get_user_data(resource));
    if (!entry) return;
    wl_resource_set_user_data(resource, nullptr);
    remove_entry(entry->impl->pinch_entries, entry);
}

void on_swipe_destroy(wl_resource* resource) {
    auto* entry = static_cast<GestureEntry*>(wl_resource_get_user_data(resource));
    if (!entry) return;
    wl_resource_set_user_data(resource, nullptr);
    remove_entry(entry->impl->swipe_entries, entry);
}

void on_hold_destroy(wl_resource* resource) {
    auto* entry = static_cast<GestureEntry*>(wl_resource_get_user_data(resource));
    if (!entry) return;
    wl_resource_set_user_data(resource, nullptr);
    remove_entry(entry->impl->hold_entries, entry);
}

void generic_destroy_request(wl_client*, wl_resource* resource) {
    wl_resource_destroy(resource);
}

const struct zwp_pointer_gesture_pinch_v1_interface pinch_requests = {
    .destroy = generic_destroy_request,
};

const struct zwp_pointer_gesture_swipe_v1_interface swipe_requests = {
    .destroy = generic_destroy_request,
};

const struct zwp_pointer_gesture_hold_v1_interface hold_requests = {
    .destroy = generic_destroy_request,
};

void get_swipe_gesture_request(wl_client* client, wl_resource* resource,
                               uint32_t id, wl_resource* /*pointer*/) {
    auto* impl = static_cast<PointerGesturesManager::Impl*>(
        wl_resource_get_user_data(resource));
    if (!impl) return;
    wl_resource* obj = wl_resource_create(client, &zwp_pointer_gesture_swipe_v1_interface,
                                          wl_resource_get_version(resource), id);
    if (!obj) return;
    auto* entry = new GestureEntry{impl, obj, client};
    wl_resource_set_implementation(obj, &swipe_requests, entry, on_swipe_destroy);
    impl->swipe_entries.push_back(entry);
}

void get_pinch_gesture_request(wl_client* client, wl_resource* resource,
                               uint32_t id, wl_resource* /*pointer*/) {
    auto* impl = static_cast<PointerGesturesManager::Impl*>(
        wl_resource_get_user_data(resource));
    if (!impl) return;
    wl_resource* obj = wl_resource_create(client, &zwp_pointer_gesture_pinch_v1_interface,
                                          wl_resource_get_version(resource), id);
    if (!obj) return;
    auto* entry = new GestureEntry{impl, obj, client};
    wl_resource_set_implementation(obj, &pinch_requests, entry, on_pinch_destroy);
    impl->pinch_entries.push_back(entry);
}

void release_request(wl_client*, wl_resource* resource) {
    wl_resource_destroy(resource);
}

void get_hold_gesture_request(wl_client* client, wl_resource* resource,
                              uint32_t id, wl_resource* /*pointer*/) {
    auto* impl = static_cast<PointerGesturesManager::Impl*>(
        wl_resource_get_user_data(resource));
    if (!impl) return;
    wl_resource* obj = wl_resource_create(client, &zwp_pointer_gesture_hold_v1_interface,
                                          wl_resource_get_version(resource), id);
    if (!obj) return;
    auto* entry = new GestureEntry{impl, obj, client};
    wl_resource_set_implementation(obj, &hold_requests, entry, on_hold_destroy);
    impl->hold_entries.push_back(entry);
}

const struct zwp_pointer_gestures_v1_interface manager_requests = {
    .get_swipe_gesture = get_swipe_gesture_request,
    .get_pinch_gesture = get_pinch_gesture_request,
    .release = release_request,
    .get_hold_gesture = get_hold_gesture_request,
};

void bind_manager(wl_client* client, void* data, uint32_t version, uint32_t id) {
    auto* impl = static_cast<PointerGesturesManager::Impl*>(data);
    wl_resource* resource = wl_resource_create(
        client, &zwp_pointer_gestures_v1_interface,
        std::min(static_cast<int>(version), 3), id);
    if (!resource) return;
    wl_resource_set_implementation(resource, &manager_requests, impl, nullptr);
}

}  // namespace

PointerGesturesManager::PointerGesturesManager(wl_display* display)
    : impl_(new Impl) {
    if (!display) return;
    global_ = wl_global_create(display, &zwp_pointer_gestures_v1_interface, 3,
                               impl_, bind_manager);
}

PointerGesturesManager::~PointerGesturesManager() {
    if (impl_) {
        auto teardown = [](std::vector<GestureEntry*>& list) {
            std::vector<GestureEntry*> copy;
            copy.swap(list);
            for (GestureEntry* e : copy) {
                if (e->object) wl_resource_set_user_data(e->object, nullptr);
                delete e;
            }
        };
        teardown(impl_->pinch_entries);
        teardown(impl_->swipe_entries);
        teardown(impl_->hold_entries);
    }
    if (global_) {
        wl_global_destroy(global_);
        global_ = nullptr;
    }
    delete impl_;
    impl_ = nullptr;
}

bool PointerGesturesManager::hasPinchListener(wl_resource* surface_res) const {
    if (!impl_ || !surface_res) return false;
    wl_client* target_client = wl_resource_get_client(surface_res);
    if (!target_client) return false;
    for (const GestureEntry* e : impl_->pinch_entries) {
        if (e->client == target_client && e->object) return true;
    }
    return false;
}

bool PointerGesturesManager::sendPinchBegin(wl_resource* surface_res,
                                            std::uint32_t serial,
                                            std::uint32_t time_ms,
                                            std::uint32_t fingers) {
    if (!impl_ || !surface_res) return false;
    wl_client* target_client = wl_resource_get_client(surface_res);
    if (!target_client) return false;
    bool sent = false;
    for (GestureEntry* e : impl_->pinch_entries) {
        if (e->client == target_client && e->object) {
            zwp_pointer_gesture_pinch_v1_send_begin(e->object, serial, time_ms,
                                                    surface_res, fingers);
            sent = true;
        }
    }
    if (sent) impl_->active_pinch_surface = surface_res;
    return sent;
}

bool PointerGesturesManager::sendPinchUpdate(wl_resource* surface_res,
                                             std::uint32_t time_ms,
                                             double dx, double dy,
                                             double scale, double rotation) {
    if (!impl_) return false;
    wl_resource* target = surface_res ? surface_res : impl_->active_pinch_surface;
    if (!target) return false;
    wl_client* target_client = wl_resource_get_client(target);
    if (!target_client) return false;
    bool sent = false;
    for (GestureEntry* e : impl_->pinch_entries) {
        if (e->client == target_client && e->object) {
            zwp_pointer_gesture_pinch_v1_send_update(
                e->object, time_ms,
                wl_fixed_from_double(dx), wl_fixed_from_double(dy),
                wl_fixed_from_double(scale), wl_fixed_from_double(rotation));
            sent = true;
        }
    }
    return sent;
}

bool PointerGesturesManager::sendPinchEnd(wl_resource* surface_res,
                                          std::uint32_t serial,
                                          std::uint32_t time_ms,
                                          bool cancelled) {
    if (!impl_) return false;
    wl_resource* target = surface_res ? surface_res : impl_->active_pinch_surface;
    impl_->active_pinch_surface = nullptr;
    if (!target) return false;
    wl_client* target_client = wl_resource_get_client(target);
    if (!target_client) return false;
    bool sent = false;
    for (GestureEntry* e : impl_->pinch_entries) {
        if (e->client == target_client && e->object) {
            zwp_pointer_gesture_pinch_v1_send_end(e->object, serial, time_ms,
                                                  cancelled ? 1u : 0u);
            sent = true;
        }
    }
    return sent;
}

}  // namespace finn::comp
