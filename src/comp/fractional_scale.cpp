// wp_fractional_scale_v1 implementation over raw libwayland-server.
// See fractional_scale.hpp for why this exists. The generated protocol
// header (wayland-scanner, server-header) provides the interface structs
// (which double as the request vtables in this scanner version) and the
// preferred_scale event sender.

#include "comp/fractional_scale.hpp"

#include "finn-fractional-scale-v1-protocol.h"

#include <wayland-server-core.h>

#include <algorithm>
#include <cstddef>
#include <cmath>
#include <vector>

namespace finn::comp {
namespace {

struct FractionalEntry {
    FractionalScaleManager::Impl* impl = nullptr;
    wl_resource* object = nullptr;   // wp_fractional_scale_v1
    wl_resource* surface = nullptr;  // wl_surface it applies to
    wl_listener surface_destroy{};
};

}  // namespace

struct FractionalScaleManager::Impl {
    std::vector<FractionalEntry*> entries;
    uint32_t scale120 = 120;
};

namespace {

void destroy_entry(FractionalEntry* entry) {
    if (!entry) return;
    wl_list_remove(&entry->surface_destroy.link);
    std::erase(entry->impl->entries, entry);
    delete entry;
}

void on_fractional_destroy(wl_resource* resource) {
    auto* entry = static_cast<FractionalEntry*>(wl_resource_get_user_data(resource));
    if (!entry) return;
    wl_resource_set_user_data(resource, nullptr);
    entry->object = nullptr;
    destroy_entry(entry);
}

void on_surface_destroy(wl_listener* listener, void*) {
    auto* entry = reinterpret_cast<FractionalEntry*>(
        reinterpret_cast<char*>(listener) - offsetof(FractionalEntry, surface_destroy));
    if (entry->object) {
        wl_resource* object = entry->object;
        entry->object = nullptr;
        // Fires on_fractional_destroy, which removes and deletes entry.
        // Do not touch entry afterwards.
        wl_resource_destroy(object);
    }
}

void fractional_destroy_request(wl_client*, wl_resource* resource) {
    wl_resource_destroy(resource);
}

const struct wp_fractional_scale_v1_interface fractional_requests = {
    .destroy = fractional_destroy_request,
};

void manager_destroy_request(wl_client*, wl_resource* resource) {
    wl_resource_destroy(resource);
}

void get_fractional_scale_request(wl_client* client, wl_resource* resource,
                                  uint32_t new_id, wl_resource* surface) {
    auto* impl = static_cast<FractionalScaleManager::Impl*>(
        wl_resource_get_user_data(resource));
    if (!impl || !surface) return;
    for (const FractionalEntry* e : impl->entries) {
        if (e->surface == surface) {
            wl_resource_post_error(resource,
                                   WP_FRACTIONAL_SCALE_MANAGER_V1_ERROR_FRACTIONAL_SCALE_EXISTS,
                                   "fractional_scale object already exists for surface");
            return;
        }
    }
    wl_resource* object = wl_resource_create(client, &wp_fractional_scale_v1_interface,
                                             wl_resource_get_version(resource), new_id);
    if (!object) return;
    auto* entry = new FractionalEntry{};
    entry->impl = impl;
    entry->object = object;
    entry->surface = surface;
    entry->surface_destroy.notify = on_surface_destroy;
    wl_resource_set_implementation(object, &fractional_requests, entry, on_fractional_destroy);
    wl_resource_add_destroy_listener(surface, &entry->surface_destroy);
    impl->entries.push_back(entry);
    wp_fractional_scale_v1_send_preferred_scale(object, impl->scale120);
}

const struct wp_fractional_scale_manager_v1_interface manager_requests = {
    .destroy = manager_destroy_request,
    .get_fractional_scale = get_fractional_scale_request,
};

void bind_manager(wl_client* client, void* data, uint32_t version, uint32_t id) {
    auto* impl = static_cast<FractionalScaleManager::Impl*>(data);
    wl_resource* resource = wl_resource_create(client, &wp_fractional_scale_manager_v1_interface,
                                               static_cast<int>(version), id);
    if (!resource) return;
    wl_resource_set_implementation(resource, &manager_requests, impl, nullptr);
}

}  // namespace

FractionalScaleManager::FractionalScaleManager(wl_display* display)
    : impl_(new Impl) {
    if (!display) return;
    global_ = wl_global_create(display, &wp_fractional_scale_manager_v1_interface, 1,
                               impl_, bind_manager);
}

FractionalScaleManager::~FractionalScaleManager() {
    if (global_) wl_global_destroy(global_);
    if (impl_) {
        // Destroying each object fires on_fractional_destroy, which
        // removes and deletes its entry.
        while (!impl_->entries.empty()) {
            FractionalEntry* entry = impl_->entries.front();
            wl_resource* object = entry->object;
            entry->object = nullptr;
            if (object) {
                wl_resource_destroy(object);
            } else {
                destroy_entry(entry);
            }
        }
        delete impl_;
    }
}

double FractionalScaleManager::preferredScaleFor(const wl_resource* surface) const {
    if (impl_ && surface) {
        for (const auto* entry : impl_->entries) {
            if (entry->surface == surface) return impl_->scale120 / 120.0;
        }
    }
    return 0;
}

void FractionalScaleManager::setPreferredScale(double scale) {
    if (!impl_) return;
    const double clamped = std::clamp(scale, 0.25, 8.0);
    const uint32_t scale120 = static_cast<uint32_t>(std::lround(clamped * 120.0));
    if (scale120 == scale120_ && global_ != nullptr) return;
    scale120_ = scale120;
    impl_->scale120 = scale120;
    for (FractionalEntry* e : impl_->entries) {
        if (e->object) {
            wp_fractional_scale_v1_send_preferred_scale(e->object, scale120);
        }
    }
}

}  // namespace finn::comp
