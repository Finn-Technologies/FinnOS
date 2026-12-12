#if defined(__linux__)
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#endif

#include "darwin/objc_runtime.hpp"

#include "darwin/compat_symbols.hpp"
#include "darwin/foundation.hpp"

#include <cerrno>
#include <sys/mman.h>
#include <unistd.h>
#include <dlfcn.h>

#if defined(__APPLE__)
#include <libkern/OSCacheControl.h>
#include <mach/mach.h>
#include <pthread.h>
#elif defined(__linux__)
#include <sys/uio.h>
#endif

#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <unordered_set>
#include <vector>

namespace finn::darwin {
namespace {

// Refcount header stored immediately before every heap-allocated ObjcObject
// created by finn_objc_alloc_object. Magic lets us safely distinguish heap
// objects from static Mach-O __cfstring literals or Class objects.
inline constexpr std::uint64_t kObjcHeapMagic = 0x46494e4e4f424a31ull;  // "FINNOBJ1"

struct ObjcHeapHeader {
    std::uint64_t magic;
    std::atomic<std::int64_t> refcount;
};

struct RuntimeState {
    std::mutex mu;
    std::mutex methods_mu;
    std::unordered_set<ObjcImp*> method_handles;
    bool initialized = false;
    std::unordered_map<std::string, const char*> selectors;
    std::unordered_map<std::string, ObjcClass*> classes;
    std::unordered_map<void*, ObjcClass*> mach_class_map;
    std::unordered_map<std::string, void*> msgsend_stubs;
    std::unordered_set<const void*> interned_sels;
    std::vector<ObjcClass*> owned_classes;
    std::vector<std::string*> owned_sel_strings;
    // Base pointers (header starts) of live finn_objc_alloc_object
    // allocations. Release validates against this set before reading any
    // header bytes: guests routinely release foreign/autoreleased pointers
    // that are not ours, and dereferencing their "header" is a wild read.
    std::unordered_set<void*> live_allocs;
    // Bases freed through finn_objc_release (bounded; cleared when huge).
    // Message-dispatch validation must not read isa from these: the memory
    // may already be recycled, and ASan rightly reports the read as UAF.
    std::unordered_set<void*> freed_allocs;
    // ro->ivars addresses whose offset slots were already delta-patched
    // (guards against a class realized under two different address keys).
    std::unordered_set<std::uintptr_t> patched_ivar_lists;
    // (preferred_base, host_base) per mapped guest image.
    std::vector<std::pair<std::uintptr_t, std::uintptr_t>> guest_images;
    ObjcClass* cfstring_class = nullptr;

    // Executable stub pool for _objc_msgSend$<selector> trampolines
    std::uint8_t* stub_page = nullptr;
    std::size_t stub_used = 0;
    std::size_t stub_cap = 0;
};

RuntimeState& rt() {
    static RuntimeState state;
    return state;
}

thread_local std::vector<std::vector<ObjcId>> g_autorelease_pools;

static bool guest_pointer_is_mapped(std::uintptr_t value);

ObjcHeapHeader* heap_header_of(ObjcId obj) {
    if (!obj) return nullptr;
    const auto addr = reinterpret_cast<std::uintptr_t>(obj);
    auto* base = reinterpret_cast<void*>(addr - sizeof(ObjcHeapHeader));
    {
        std::lock_guard<std::mutex> lk(rt().mu);
        if (rt().live_allocs.find(base) == rt().live_allocs.end()) {
            if (std::getenv("FINN_DARWIN_RELEASE_DEBUG")) {
                std::fprintf(stderr, "finn-darwin[release-debug]: foreign release %p ignored\n",
                             (void*)obj);
            }
            return nullptr;
        }
    }
    auto* hdr = reinterpret_cast<ObjcHeapHeader*>(base);
    if (hdr->magic != kObjcHeapMagic) return nullptr;
    return hdr;
}

// Darwin Mach-O ObjC ABI v2 structs (64-bit)
struct MachObjcClass {
    std::uintptr_t isa;
    std::uintptr_t superclass;
    std::uintptr_t cache_buckets;
    std::uintptr_t cache_mask;
    std::uintptr_t data_bits;  // Low 3 bits are flags; pointer is class_ro_t*
};

struct MachObjcClassRo {
    std::uint32_t flags;
    std::uint32_t instance_start;
    std::uint32_t instance_size;
    std::uint32_t reserved;
    std::uintptr_t ivar_layout;
    const char* name;
    std::uintptr_t base_methods;
    std::uintptr_t base_protocols;
    std::uintptr_t ivars;
    std::uintptr_t weak_ivar_layout;
    std::uintptr_t base_properties;
};

struct MachObjcMethodList {
    std::uint32_t entsize_and_flags;
    std::uint32_t count;
};

struct MachObjcMethod64 {
    const char* name;
    const char* types;
    ObjcImp imp;
};

struct MachObjcRelativeMethod {
    std::int32_t name_offset;
    std::int32_t types_offset;
    std::int32_t imp_offset;
};

struct MachObjcIvarList {
    std::uint32_t entsize;
    std::uint32_t count;
};

struct MachObjcIvar {
    std::int32_t* offset;
    const char* name;
    const char* type;
    std::uint32_t alignment;
    std::uint32_t size;
};

struct MachObjcCategory {
    const char* name;
    std::uintptr_t cls;
    std::uintptr_t instance_methods;
    std::uintptr_t class_methods;
    std::uintptr_t protocols;
    std::uintptr_t properties;
};

static std::uintptr_t rebase_guest_va(std::uintptr_t va);

void import_mach_method_list(ObjcClass* target_cls, std::uintptr_t list_addr) {
    if (!target_cls || list_addr == 0) return;
    if (!guest_pointer_is_mapped(list_addr)) {
        list_addr = rebase_guest_va(list_addr);
    }
    if (!guest_pointer_is_mapped(list_addr)) return;
    const auto* list = reinterpret_cast<const MachObjcMethodList*>(list_addr);
    const std::uint32_t flags = list->entsize_and_flags;
    const bool is_relative = (flags & 0x80000000u) != 0;
    const bool is_direct_sel = (flags & 0x40000000u) != 0;
    const std::uint32_t entsize = flags & 0x0000ffffu;
    const auto* base = reinterpret_cast<const std::uint8_t*>(list + 1);

    for (std::uint32_t i = 0; i < list->count; ++i) {
        const std::uint8_t* elem = base + static_cast<std::size_t>(i) * entsize;
        if (is_relative) {
            const auto* rm = reinterpret_cast<const MachObjcRelativeMethod*>(elem);
            const std::uintptr_t name_field_addr = reinterpret_cast<std::uintptr_t>(&rm->name_offset);
            const std::uintptr_t imp_field_addr = reinterpret_cast<std::uintptr_t>(&rm->imp_offset);
            const std::uintptr_t name_target =
                static_cast<std::uintptr_t>(static_cast<std::intptr_t>(name_field_addr) + rm->name_offset);
            const char* sel_str = nullptr;
            if (is_direct_sel) {
                sel_str = reinterpret_cast<const char*>(name_target);
            } else {
                // Indirect relative method list points to a selref pointer (const char**)
                sel_str = *reinterpret_cast<const char* const*>(name_target);
            }
            const std::uintptr_t imp_target =
                static_cast<std::uintptr_t>(static_cast<std::intptr_t>(imp_field_addr) + rm->imp_offset);
            if (sel_str && imp_target) {
                const auto types = reinterpret_cast<std::uintptr_t>(&rm->types_offset) + rm->types_offset;
                finn_class_addMethod(target_cls, finn_sel_registerName(sel_str),
                                     reinterpret_cast<ObjcImp>(imp_target),
                                     rm->types_offset ? reinterpret_cast<const char*>(types) : nullptr);
            }
        } else {
            const auto* m = reinterpret_cast<const MachObjcMethod64*>(elem);
            if (m->name && m->imp) {
                finn_class_addMethod(target_cls, finn_sel_registerName(m->name), m->imp,
                                     m->types ? m->types : "");
            }
        }
    }
}

// A guest Mach-O's ObjC sections can contain pointers whose target was not
// mapped (e.g. a class reference into a weak-framework dylib we don't load).
// Never dereference such a pointer: validate that the byte is readable
// first.  The probe must not itself fault: an msync-based check reports
// success for file-backed pages past EOF, and reading those delivers
// SIGBUS to the process (the intermittent startup crash).  A one-byte
// kernel-mediated read (vm_read_overwrite / process_vm_readv) fails
// cleanly for unmapped and past-EOF addresses alike.
static bool guest_pointer_is_mapped(std::uintptr_t value) {
    if (value == 0) return false;
#if defined(__APPLE__)
    unsigned char byte = 0;
    vm_size_t copied = 0;
    return ::vm_read_overwrite(::mach_task_self(), static_cast<vm_address_t>(value), 1,
                              reinterpret_cast<vm_address_t>(&byte), &copied) == KERN_SUCCESS &&
           copied == 1;
#elif defined(__linux__)
    unsigned char byte = 0;
    struct iovec local{&byte, 1};
    struct iovec remote{reinterpret_cast<void*>(value), 1};
    const ssize_t n = ::process_vm_readv(::getpid(), &local, 1, &remote, 1, 0);
    if (n == 1) return true;
    if (n < 0 && errno != EPERM && errno != ESRCH) return false;
    const long page_size = ::sysconf(_SC_PAGESIZE);
    if (page_size <= 0) return false;
    const std::uintptr_t page = value & ~static_cast<std::uintptr_t>(page_size - 1);
    unsigned char vec = 0;
    return ::mincore(reinterpret_cast<void*>(page), static_cast<std::size_t>(page_size),
                     &vec) == 0 &&
           vec != 0;
#else
    const long page_size = ::sysconf(_SC_PAGESIZE);
    if (page_size <= 0) return false;
    const std::uintptr_t page = value & ~static_cast<std::uintptr_t>(page_size - 1);
    return ::msync(reinterpret_cast<void*>(page),
                   static_cast<std::size_t>(page_size), MS_ASYNC) == 0;
#endif
}

static std::uintptr_t rebase_guest_va(std::uintptr_t va) {
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    for (const auto& [preferred, host] : state.guest_images) {
        if (va >= preferred && va < preferred + 0x10000000ull) {
            const std::uintptr_t rebased = host + (va - preferred);
            if (rebased == va) return va;
            // Only rebase when the result is actually mapped; a stale or
            // overlapping registration must not poison a valid pointer.
            return guest_pointer_is_mapped(rebased) ? rebased : va;
        }
    }
    return va;
}

ObjcClass* lookup_or_realize_mach_class(std::uintptr_t raw_ptr) {
    if (raw_ptr == 0 || !guest_pointer_is_mapped(raw_ptr)) return nullptr;
    auto& state = rt();

    // Already a FinnOS ObjcClass*?
    for (ObjcClass* c : state.owned_classes) {
        if (reinterpret_cast<std::uintptr_t>(c) == raw_ptr) return c;
    }
    // Translate an unrebased guest VA (preferred base space, left behind
    // by bind fixups to same-image classes) to its host mapping. Done
    // only after the known-class checks above so already-host pointers
    // that happen to fall in the preferred range are not poisoned, and
    // only when the rebased address plausibly is a class struct (its ro
    // name is a readable identifier) while the original is not.
    {
        const std::uintptr_t rebased = rebase_guest_va(raw_ptr);
        auto plausible_class = [](std::uintptr_t p) {
            if (!p || !guest_pointer_is_mapped(p) || !guest_pointer_is_mapped(p + 39)) {
                return false;
            }
            const auto* mc2 = reinterpret_cast<const MachObjcClass*>(p);
            const std::uintptr_t ro_raw = mc2->data_bits & ~static_cast<std::uintptr_t>(0x7u);
            const std::uintptr_t ro_candidates[2] = {ro_raw, rebase_guest_va(ro_raw)};
            for (std::uintptr_t ro2 : ro_candidates) {
                if (!ro2 || !guest_pointer_is_mapped(ro2) ||
                    !guest_pointer_is_mapped(ro2 + 55)) {
                    continue;
                }
                const auto* ro = reinterpret_cast<const MachObjcClassRo*>(ro2);
                if (ro->instance_size > (1u << 20)) continue;
                bool bm_ok = true;
                if (ro->base_methods != 0) {
                    bm_ok = false;
                    for (std::uintptr_t bm :
                         {ro->base_methods, rebase_guest_va(ro->base_methods)}) {
                        if (!bm || !guest_pointer_is_mapped(bm) ||
                            !guest_pointer_is_mapped(bm + 7)) {
                            continue;
                        }
                        const auto* mh = reinterpret_cast<const std::uint32_t*>(bm);
                        const std::uint32_t entsize = mh[0] & 0xffffu;
                        if (entsize >= 12 && entsize <= 32 && mh[1] <= 100000) {
                            bm_ok = true;
                            break;
                        }
                    }
                }
                if (!bm_ok) continue;
                for (std::uintptr_t nm_addr :
                     {reinterpret_cast<std::uintptr_t>(ro->name),
                      rebase_guest_va(reinterpret_cast<std::uintptr_t>(ro->name))}) {
                    if (!nm_addr || !guest_pointer_is_mapped(nm_addr) ||
                        !guest_pointer_is_mapped(nm_addr + 63)) {
                        continue;
                    }
                    const char* nm = reinterpret_cast<const char*>(nm_addr);
                    bool printable = true;
                    for (int i = 0; i < 64 && nm[i]; ++i) {
                        const char ch = nm[i];
                        const bool ok = (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') ||
                                        (ch >= '0' && ch <= '9') || ch == '_' || ch == '$';
                        if (!ok) printable = false;
                    }
                    if (printable) return true;
                }
            }
            return false;
        };
        const bool rebased_known =
            rebased != raw_ptr &&
            state.mach_class_map.count(reinterpret_cast<void*>(rebased)) != 0;
        if (rebased != raw_ptr &&
            (rebased_known || (plausible_class(rebased) && !plausible_class(raw_ptr)))) {
            if (std::getenv("FINN_DARWIN_CLASS_DEBUG")) {
                std::fprintf(stderr,
                             "finn-darwin[class-debug]: rebase raw=%p rebased=%p plausible_raw=%d plausible_rebased=%d known=%d\n",
                             (void*)raw_ptr, (void*)rebased, plausible_class(raw_ptr) ? 1 : 0,
                             plausible_class(rebased) ? 1 : 0, rebased_known ? 1 : 0);
            }
            raw_ptr = rebased;
        }
    }
    if (guest_pointer_is_mapped(raw_ptr)) {
        void* indirect = *reinterpret_cast<void**>(raw_ptr);
        // Try the slot contents as-is first (already-bound bridge class
        // pointers live in the same numeric range as guest preferred VAs,
        // so rebasing unconditionally would corrupt them), then rebased.
        for (int attempt = 0; attempt < 2 && indirect; ++attempt) {
            if (attempt == 1) {
                indirect = reinterpret_cast<void*>(
                    rebase_guest_va(reinterpret_cast<std::uintptr_t>(indirect)));
                if (!indirect || indirect == *reinterpret_cast<void**>(raw_ptr)) break;
            }
            for (ObjcClass* c : state.owned_classes) {
                if (reinterpret_cast<void*>(c) == indirect && !c->is_meta) return c;
            }
            if (auto it = state.mach_class_map.find(indirect);
                it != state.mach_class_map.end() && !it->second->is_meta) {
                return it->second;
            }
        }
        // The slot may point straight at a guest class struct (same-image
        // superclass): realize it recursively instead of interpreting the
        // slot itself as a class struct. Only when the slot address is NOT
        // itself a plausible class struct (a real class struct's isa also
        // plausibly reads as a name — its metaclass's).
        auto ro_name_plausible = [](std::uintptr_t p) {
            if (!p || !guest_pointer_is_mapped(p) || !guest_pointer_is_mapped(p + 39)) {
                return false;
            }
            const auto* mc2 = reinterpret_cast<const MachObjcClass*>(p);
            const std::uintptr_t ro2 = mc2->data_bits & ~static_cast<std::uintptr_t>(0x7u);
            if (!ro2 || !guest_pointer_is_mapped(ro2) || !guest_pointer_is_mapped(ro2 + 55)) {
                return false;
            }
            const auto* ro = reinterpret_cast<const MachObjcClassRo*>(ro2);
            if (ro->instance_size > (1u << 20)) return false;
            if (ro->base_methods != 0) {
                if (!guest_pointer_is_mapped(ro->base_methods) ||
                    !guest_pointer_is_mapped(ro->base_methods + 7)) {
                    return false;
                }
                const auto* mh = reinterpret_cast<const std::uint32_t*>(ro->base_methods);
                const std::uint32_t entsize = mh[0] & 0xffffu;
                if (entsize < 12 || entsize > 32 || mh[1] > 100000) return false;
            }
            const char* nm = ro->name;
            if (!nm || !guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(nm)) ||
                !guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(nm) + 63)) {
                return false;
            }
            for (int i = 0; i < 64 && nm[i]; ++i) {
                const char ch = nm[i];
                const bool ok = (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') ||
                                (ch >= '0' && ch <= '9') || ch == '_' || ch == '$';
                if (!ok) return false;
            }
            return true;
        };
        void* raw_indirect = *reinterpret_cast<void**>(raw_ptr);
        if (raw_indirect && raw_indirect != reinterpret_cast<void*>(raw_ptr) &&
            guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(raw_indirect)) &&
            !ro_name_plausible(raw_ptr) &&
            ro_name_plausible(reinterpret_cast<std::uintptr_t>(raw_indirect))) {
            if (ObjcClass* cls = lookup_or_realize_mach_class(
                    reinterpret_cast<std::uintptr_t>(raw_indirect))) {
                return cls;
            }
        }
        // Indirect superclass slots can chain two hops: a class's
        // superclass field points at a __objc_superrefs slot, whose
        // contents point at a __objc_classrefs slot, whose contents are
        // the (bridge or Mach-O) superclass.  Follow slot contents a
        // bounded number of times, resolving owned/realized classes and
        // plausible Mach-O class structs at each hop.  A real class
        // struct is plausible itself and stops the walk immediately.
        if (!ro_name_plausible(raw_ptr)) {
            void* chain_cur = reinterpret_cast<void*>(raw_ptr);
            void* visited[4] = {};
            for (int depth = 0; depth < 4; ++depth) {
                bool seen = false;
                for (void* v : visited) {
                    if (v == chain_cur) seen = true;
                }
                if (seen || !chain_cur) break;
                visited[depth] = chain_cur;
                if (depth > 0) {
                    for (ObjcClass* c : state.owned_classes) {
                        if (reinterpret_cast<void*>(c) == chain_cur && !c->is_meta) return c;
                    }
                    if (auto it = state.mach_class_map.find(chain_cur);
                        it != state.mach_class_map.end() && !it->second->is_meta) {
                        return it->second;
                    }
                    if (guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(chain_cur)) &&
                        ro_name_plausible(reinterpret_cast<std::uintptr_t>(chain_cur))) {
                        if (ObjcClass* cls = lookup_or_realize_mach_class(
                                reinterpret_cast<std::uintptr_t>(chain_cur))) {
                            return cls;
                        }
                    }
                    const std::uintptr_t reb = rebase_guest_va(
                        reinterpret_cast<std::uintptr_t>(chain_cur));
                    if (reb != reinterpret_cast<std::uintptr_t>(chain_cur) &&
                        guest_pointer_is_mapped(reb) && ro_name_plausible(reb)) {
                        if (ObjcClass* cls = lookup_or_realize_mach_class(reb)) {
                            return cls;
                        }
                    }
                }
                if (!guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(chain_cur))) {
                    break;
                }
                chain_cur = *reinterpret_cast<void**>(chain_cur);
            }
        }
    }
    if (auto it = state.mach_class_map.find(reinterpret_cast<void*>(raw_ptr));
        it != state.mach_class_map.end()) {
        return it->second;
    }

    if (auto it = state.mach_class_map.find(reinterpret_cast<void*>(raw_ptr));
        it != state.mach_class_map.end()) {
        return it->second;
    }

    const auto* mc = reinterpret_cast<const MachObjcClass*>(raw_ptr);
    std::uintptr_t ro_ptr = mc->data_bits & ~static_cast<std::uintptr_t>(0x7u);
    {
        auto ro_name_ok = [](std::uintptr_t rp) {
            if (!rp || !guest_pointer_is_mapped(rp) || !guest_pointer_is_mapped(rp + 55)) {
                return false;
            }
            const auto* r = reinterpret_cast<const MachObjcClassRo*>(rp);
            for (std::uintptr_t nm_addr :
                 {reinterpret_cast<std::uintptr_t>(r->name),
                  rebase_guest_va(reinterpret_cast<std::uintptr_t>(r->name))}) {
                if (!nm_addr || !guest_pointer_is_mapped(nm_addr)) continue;
                const char* nm = reinterpret_cast<const char*>(nm_addr);
                bool printable = true;
                for (int i = 0; i < 64 && nm[i]; ++i) {
                    const char ch = nm[i];
                    const bool ok = (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') ||
                                    (ch >= '0' && ch <= '9') || ch == '_' || ch == '$';
                    if (!ok) printable = false;
                }
                if (printable) return true;
            }
            return false;
        };
        const std::uintptr_t rebased_ro = rebase_guest_va(ro_ptr);
        if (!ro_name_ok(ro_ptr) && rebased_ro != ro_ptr && ro_name_ok(rebased_ro)) {
            ro_ptr = rebased_ro;
        }
    }
    if (ro_ptr == 0 || !guest_pointer_is_mapped(ro_ptr)) return nullptr;
    const auto* ro = reinterpret_cast<const MachObjcClassRo*>(ro_ptr);
    if (ro->instance_size > (1u << 20)) return nullptr;
    const char* ro_name_ptr = reinterpret_cast<const char*>(
        guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(ro->name))
            ? reinterpret_cast<std::uintptr_t>(ro->name)
            : rebase_guest_va(reinterpret_cast<std::uintptr_t>(ro->name)));
    const char* cname = (ro->name != 0 &&
                         guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(ro_name_ptr)))
                            ? ro_name_ptr
                            : "UnnamedMachClass";

    ObjcClass* super_cls = nullptr;
    if (mc->superclass != 0) {
        super_cls = lookup_or_realize_mach_class(mc->superclass);
    }
    if (std::getenv("FINN_DARWIN_CLASS_DEBUG") &&
        (std::getenv("FINN_DARWIN_CLASS_DEBUG")[0] == '2' ||
         std::strstr(cname, "Window") || std::strstr(cname, "ViewController") ||
         std::strstr(cname, "EventCenter") || std::strstr(cname, "MoView"))) {
        void* indirect = guest_pointer_is_mapped(mc->superclass)
                             ? *reinterpret_cast<void**>(mc->superclass)
                             : nullptr;
        // Parse the superclass struct's own ro name when it is a direct
        // Mach-O class pointer, to see the raw chain before resolution.
        const char* super_name = "?";
        if (mc->superclass && guest_pointer_is_mapped(mc->superclass)) {
            const auto* smc = reinterpret_cast<const MachObjcClass*>(mc->superclass);
            const std::uintptr_t sro = smc->data_bits & ~static_cast<std::uintptr_t>(0x7u);
            if (sro && guest_pointer_is_mapped(sro)) {
                const char* nm = reinterpret_cast<const MachObjcClassRo*>(sro)->name;
                if (nm && guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(nm))) {
                    super_name = nm;
                }
            }
        }
        std::fprintf(stderr,
                     "finn-darwin[class-debug]: %s superclass_raw=%p mapped=%d indirect=%p super_name=%s resolved=%s ro_instance_size=%u super_instance_size=%zu\n",
                     cname, (void*)mc->superclass,
                     guest_pointer_is_mapped(mc->superclass) ? 1 : 0, indirect, super_name,
                     super_cls ? super_cls->name.c_str() : "<null>", ro->instance_size,
                     super_cls ? super_cls->instance_size : std::size_t{0});
        if (std::strstr(cname, "EventCenter") && mc->superclass) {
            const std::uintptr_t rebased_super = rebase_guest_va(mc->superclass);
            const char* rebased_name = "?";
            if (rebased_super != mc->superclass &&
                guest_pointer_is_mapped(rebased_super)) {
                const auto* smc2 =
                    reinterpret_cast<const MachObjcClass*>(rebased_super);
                const std::uintptr_t sro2 = smc2->data_bits & ~static_cast<std::uintptr_t>(0x7u);
                if (sro2 && guest_pointer_is_mapped(sro2)) {
                    const char* nm2 = reinterpret_cast<const MachObjcClassRo*>(sro2)->name;
                    if (nm2 && guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(nm2))) {
                        rebased_name = nm2;
                    }
                }
            }
            std::fprintf(stderr,
                         "finn-darwin[class-debug]: EventCenter rebased_super=%p rebased_name=%s\n",
                         (void*)rebased_super, rebased_name);
        }
    }
    if (!super_cls && std::strcmp(cname, "NSObject") != 0) {
        super_cls = finn_objc_getClass("NSObject");
    }

    ObjcClass* cls = finn_objc_allocateClassPair(super_cls, cname, 0);
    cls->mach_instance_size = ro->instance_size;
    // Non-fragile ivar layout: guest ivar offsets are baked assuming the
    // superclass occupies ro->instance_start bytes (8 for framework
    // classes with hidden ivars), while bridge superclasses are larger
    // C++ structs whose fields live at those same low offsets (e.g.
    // NSViewControllerObj.view at +8).  Without adjustment, a guest
    // subclass ivar at +8 overwrites the bridge superclass's field.
    // Shift this class's ivar offset slots by the per-level delta and
    // size the allocation for bridge superclass + own ivar span.  Each
    // realized class is patched exactly once (mach_class_map below).
    {
        std::size_t assumed_super = ro->instance_start;
        if (assumed_super == 0 && super_cls) {
            assumed_super = super_cls->mach_instance_size != 0
                                ? super_cls->mach_instance_size
                                : sizeof(ObjcObject);
        }
        const std::int64_t delta =
            super_cls ? static_cast<std::int64_t>(super_cls->instance_size) -
                            static_cast<std::int64_t>(assumed_super)
                      : 0;
        const std::size_t own_span =
            ro->instance_size > assumed_super ? ro->instance_size - assumed_super : 0;
        cls->instance_size =
            std::max({static_cast<std::size_t>(sizeof(ObjcObject)),
                      super_cls ? super_cls->instance_size + own_span
                                : static_cast<std::size_t>(ro->instance_size),
                      delta == 0 ? static_cast<std::size_t>(ro->instance_size)
                                 : std::size_t{0}});
        if (ro->ivars != 0 &&
            state.patched_ivar_lists.insert(ro->ivars).second &&
            guest_pointer_is_mapped(ro->ivars) && guest_pointer_is_mapped(ro->ivars + 7)) {
            const auto* list = reinterpret_cast<const MachObjcIvarList*>(ro->ivars);
            const std::uint32_t entsize = list->entsize;
            const std::uint32_t count = list->count;
            if (entsize >= sizeof(MachObjcIvar) && count <= 4096 &&
                guest_pointer_is_mapped(ro->ivars + 8 +
                                        static_cast<std::uintptr_t>(count) * entsize - 1)) {
                for (std::uint32_t i = 0; i < count; ++i) {
                    const auto* ivar = reinterpret_cast<const MachObjcIvar*>(
                        ro->ivars + 8 + static_cast<std::uintptr_t>(i) * entsize);
                    std::int32_t* slot = ivar->offset;
                    if (!slot || !guest_pointer_is_mapped(
                                      reinterpret_cast<std::uintptr_t>(slot))) {
                        continue;
                    }
                    const std::int64_t patched = static_cast<std::int64_t>(*slot) + delta;
                    if (patched < 0 || patched >= (1 << 20)) continue;
                    if (delta != 0) *slot = static_cast<std::int32_t>(patched);
                    // Older Interface Builder outlets can be direct object ivars.
                    // Never expose scalar slots or the bridge superclass storage.
                    const auto offset = static_cast<std::size_t>(patched);
                    const auto name = reinterpret_cast<std::uintptr_t>(ivar->name);
                    if (ivar->size == sizeof(ObjcId) && offset % alignof(ObjcId) == 0 &&
                        offset >= (super_cls ? super_cls->instance_size : sizeof(ObjcObject)) &&
                        offset + sizeof(ObjcId) <= cls->instance_size &&
                        guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(ivar->type)) &&
                        *ivar->type == '@' && guest_pointer_is_mapped(name)) {
                        // Probe the next page only when the name straddles it.
                        constexpr std::size_t limit = 256;
                        const auto bound = guest_pointer_is_mapped(name + limit - 1)
                                               ? limit : 4096 - (name % 4096);
                        const auto len = ::strnlen(ivar->name, bound);
                        if (len && len < bound)
                            cls->object_ivars.emplace(std::string(ivar->name, len), offset);
                    }
                }
            }
        }
        if (std::getenv("FINN_DARWIN_CLASS_DEBUG") && delta != 0) {
            std::fprintf(stderr,
                         "finn-darwin[class-debug]: %s ivar delta=%lld assumed_super=%zu "
                         "super_size=%zu instance_size=%zu\n",
                         cname, static_cast<long long>(delta), assumed_super,
                         super_cls ? super_cls->instance_size : std::size_t{0},
                         cls->instance_size);
        }
    }
    cls->mach_class_ptr = reinterpret_cast<void*>(raw_ptr);
    state.mach_class_map[reinterpret_cast<void*>(raw_ptr)] = cls;

    import_mach_method_list(cls, ro->base_methods);

    if (mc->isa != 0) {
        const auto* meta_mc = reinterpret_cast<const MachObjcClass*>(mc->isa);
        const std::uintptr_t meta_ro_ptr =
            meta_mc->data_bits & ~static_cast<std::uintptr_t>(0x7u);
        if (meta_ro_ptr != 0) {
            const auto* meta_ro = reinterpret_cast<const MachObjcClassRo*>(meta_ro_ptr);
            import_mach_method_list(cls->isa, meta_ro->base_methods);
        }
    }

    finn_objc_registerClassPair(cls);
    return cls;
}

// --- Blocks runtime shims ---
std::uintptr_t g_objc_empty_cache[4] = {};
std::uintptr_t g_objc_empty_vtable[4] = {};

constexpr int kCopyDispose = 1 << 25;
constexpr int kGlobalBlock = 1 << 28;
constexpr std::size_t kMaxCaptureSize = 64 * 1024;

struct BlockDescriptor {
    std::uintptr_t reserved;
    std::size_t size;
    void (*copy)(void*, const void*);
    void (*dispose)(const void*);
};

void block_dtor(ObjcId self) {
    auto* b = reinterpret_cast<DarwinBlockLayout*>(self);
    if (!(b->flags & kCopyDispose)) return;
    auto* descriptor = static_cast<const BlockDescriptor*>(b->descriptor);
    if (descriptor && descriptor->dispose) descriptor->dispose(b);
}

// ARC and -copy can both own the same block. A normal runtime instance
// gives them one reference count, weak references and a final destructor.
struct BlockClasses {
    ObjcClass* global;
    ObjcClass* stack;
    ObjcClass* heap;
};
const BlockClasses& block_classes() {
    static const auto classes = [] {
        auto* root = finn_objc_getClass("NSObject");
        if (!root) {
            root = finn_objc_allocateClassPair(nullptr, "NSObject");
            finn_objc_registerClassPair(root);
        }
        auto make = [root](const char* name) {
            auto* cls = finn_objc_allocateClassPair(root, name);
            finn_objc_registerClassPair(cls);
            return cls;
        };
        BlockClasses result{make("NSConcreteGlobalBlock"), make("NSConcreteStackBlock"),
                            make("NSConcreteMallocBlock")};
        result.heap->cpp_destructor = &block_dtor;
        return result;
    }();
    return classes;
}

void* shim_block_copy(const void* block) { return finn_block_copy(block); }
void shim_block_release(const void* block) {
    finn_objc_release(static_cast<ObjcId>(const_cast<void*>(block)));
}

enum : int {
    kBlockFieldIsObject = 3,
    kBlockFieldIsBlock = 7,
    kBlockFieldIsByref = 8,
    kBlockByrefCaller = 128,
};

struct BlockByref {
    void* isa;
    BlockByref* forwarding;
    int flags;
    std::uint32_t size;
};
struct ByrefHelpers {
    void (*keep)(void*, void*);
    void (*destroy)(void*);
};

// The stack scope and every escaping block share a single forwarding
// cell. Its fields can include other blocks, so call guest helpers without
// holding the registry lock.
std::mutex g_byref_mutex;
std::unordered_map<BlockByref*, std::size_t> g_byref_owners;

BlockByref* copy_byref(BlockByref* source) {
    if (!finn_guest_range_is_mapped(source, sizeof(BlockByref))) return nullptr;
    std::unique_lock lock(g_byref_mutex);
    auto* current = source->forwarding ? source->forwarding : source;
    if (auto it = g_byref_owners.find(current); it != g_byref_owners.end()) {
        ++it->second;
        return current;
    }
    if (current != source) return nullptr;
    const bool helpers = (source->flags & kCopyDispose) != 0;
    const auto minimum = sizeof(BlockByref) + (helpers ? sizeof(ByrefHelpers) : 0);
    if (source->size < minimum || source->size > kMaxCaptureSize ||
        !finn_guest_range_is_mapped(source, source->size)) return nullptr;
    auto* cell = static_cast<BlockByref*>(std::malloc(source->size));
    if (!cell) return nullptr;
    std::memcpy(cell, source, source->size);
    source->forwarding = cell->forwarding = cell;
    g_byref_owners.emplace(cell, 2);
    lock.unlock();
    if (helpers) {
        auto* ops = reinterpret_cast<ByrefHelpers*>(cell + 1);
        if (ops->keep) ops->keep(cell, source);
    }
    return cell;
}

void release_byref(const BlockByref* source) {
    if (!source) return;
    std::unique_lock lock(g_byref_mutex);
    auto* cell = source->forwarding;
    auto it = g_byref_owners.find(cell);
    if (it == g_byref_owners.end() || --it->second) return;
    g_byref_owners.erase(it);
    lock.unlock();
    if (cell->flags & kCopyDispose) {
        auto* ops = reinterpret_cast<ByrefHelpers*>(cell + 1);
        if (ops->destroy) ops->destroy(cell);
    }
    std::free(cell);
}

void shim_block_object_assign(void* dst, const void* src, int flags) {
    if (!dst) return;
    auto* slot = static_cast<void**>(dst);
    auto* value = const_cast<void*>(src);
    if (!src || (flags & kBlockByrefCaller)) {
        *slot = value;
    } else if (flags & kBlockFieldIsByref) {
        *slot = copy_byref(static_cast<BlockByref*>(value));
    } else if ((flags & 0x7) == kBlockFieldIsBlock) {
        *slot = finn_block_copy(src);
    } else if ((flags & 0x7) == kBlockFieldIsObject) {
        *slot = finn_objc_retain(static_cast<ObjcId>(value));
    } else {
        *slot = value;
    }
}

void shim_block_object_dispose(const void* src, int flags) {
    if (!src || (flags & kBlockByrefCaller)) return;
    if (flags & kBlockFieldIsByref) {
        release_byref(static_cast<const BlockByref*>(src));
    } else if ((flags & 0x7) == kBlockFieldIsBlock || (flags & 0x7) == kBlockFieldIsObject) {
        shim_block_release(src);
    }
}

ObjcClass* resolve_class_ptr(void* raw) {
    if (!raw) return nullptr;
    auto& state = rt();
    if (auto it = state.mach_class_map.find(raw); it != state.mach_class_map.end()) {
        return it->second;
    }
    return reinterpret_cast<ObjcClass*>(raw);
}

// --- ObjC C ABI Shims ---
ObjcId shim_objc_alloc(ObjcClass* cls) {
    cls = resolve_class_ptr(cls);
    if (!cls) return nullptr;
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "alloc");
}

ObjcId shim_objc_alloc_init(ObjcClass* cls) {
    ObjcId obj = shim_objc_alloc(cls);
    if (!obj) return nullptr;
    return objc_send_name<ObjcId>(obj, "init");
}

ObjcId shim_objc_allocWithZone(ObjcClass* cls) {
    return finn_objc_alloc_object(resolve_class_ptr(cls));
}

ObjcId shim_objc_opt_new(ObjcClass* cls) {
    return shim_objc_alloc_init(cls);
}

ObjcId shim_objc_opt_self(ObjcId obj) {
    return obj;
}

ObjcClass* shim_objc_opt_class(ObjcId obj) {
    // Optimized +class returns the class itself. object_getClass would
    // return its metaclass and break predicates involving guest classes.
    return resolve_class_ptr(objc_send_name<ObjcId>(obj, "class"));
}

int shim_objc_opt_isKindOfClass(ObjcId obj, ObjcClass* cls) {
    return finn_objc_isKindOfClass(obj, cls) ? 1 : 0;
}

int shim_objc_opt_respondsToSelector(ObjcId obj, ObjcSel sel) {
    return finn_objc_respondsToSelector(obj, sel) ? 1 : 0;
}

void shim_objc_storeStrong(ObjcId* location, ObjcId obj) {
    if (!location) return;
    ObjcId prev = *location;
    if (prev == obj) return;
    finn_objc_retain(obj);
    *location = obj;
    finn_objc_release(prev);
}

ObjcId shim_objc_initWeak(ObjcId* location, ObjcId obj) {
    if (location) *location = nullptr;
    return compat_weak_store(location, obj);
}

ObjcId shim_objc_loadWeakRetained(ObjcId* location) {
    return compat_weak_load(location, &finn_objc_try_retain);
}

void shim_objc_destroyWeak(ObjcId* location) {
    compat_weak_store(location, nullptr);
}

ObjcId shim_objc_retainAutorelease(ObjcId obj) {
    return finn_objc_autorelease(finn_objc_retain(obj));
}

ObjcId shim_objc_retainAutoreleaseReturnValue(ObjcId obj) {
    return finn_objc_autorelease(finn_objc_retain(obj));
}

ObjcId shim_objc_autoreleaseReturnValue(ObjcId obj) {
    return finn_objc_autorelease(obj);
}

ObjcId shim_objc_retainAutoreleasedReturnValue(ObjcId obj) {
    return finn_objc_retain(obj);
}

void shim_objc_enumerationMutation(ObjcId) {
    std::fprintf(stderr, "finn-darwin: Objective-C collection mutated during enumeration\n");
}

// An exception reaching objc_exception_throw has no handler in the guest.
// This runtime cannot unwind through guest frames, so reproduce the
// uncaught-exception outcome (log + terminate) instead of returning.
[[noreturn]] void shim_objc_exception_throw(ObjcId exc) {
    const char* cls =
        (exc && exc->isa && !exc->isa->name.empty()) ? exc->isa->name.c_str() : "nil";
    std::fprintf(stderr, "finn-darwin: uncaught Objective-C exception (%s), terminating\n", cls);
    std::abort();
}

const char* shim_class_getName(ObjcClass* cls) {
    return cls ? cls->name.c_str() : "nil";
}

ObjcClass* shim_class_getSuperclass(ObjcClass* cls) {
    return cls ? cls->superclass : nullptr;
}

ObjcImp* shim_class_getInstanceMethod(ObjcClass* cls, ObjcSel selector) {
    if (!cls || !selector) return nullptr;
    auto& state = rt();
    cls = resolve_class_ptr(cls);
    auto sel = finn_sel_registerName(selector);
    std::lock_guard<std::mutex> lock(state.methods_mu);
    for (; cls; cls = cls->superclass) {
        auto it = cls->methods.find(sel);
        if (it == cls->methods.end()) continue;
        // Class records live for the process. An unordered_map rehash
        // preserves references to entries, including inherited methods.
        auto* handle = &it->second;
        state.method_handles.insert(handle);
        return handle;
    }
    return nullptr;
}

void shim_method_exchangeImplementations(ObjcImp* a, ObjcImp* b) {
    auto& state = rt();
    std::lock_guard<std::mutex> lock(state.methods_mu);
    if (state.method_handles.contains(a) && state.method_handles.contains(b)) std::swap(*a, *b);
}

ObjcId shim_unimplemented_sel(ObjcId self, ObjcSel sel) {
    // self may be a bogus pointer (corrupted guest capture): only read
    // isa when the allocation is provably ours (or a Mach-O class).
    const char* cls_name = "nil";
    bool self_ok = false;
    if (self) {
        auto& state = rt();
        std::lock_guard<std::mutex> lk(state.mu);
        const auto base = reinterpret_cast<void*>(
            reinterpret_cast<std::uintptr_t>(self) - sizeof(ObjcHeapHeader));
        self_ok = state.live_allocs.count(base) != 0 ||
                  state.mach_class_map.count(reinterpret_cast<void*>(self)) != 0 ||
                  std::find(state.owned_classes.begin(), state.owned_classes.end(),
                            reinterpret_cast<ObjcClass*>(self)) != state.owned_classes.end();
    }
    if (self_ok && self->isa && self->isa->name.c_str()) {
        cls_name = self->isa->name.c_str();
    }
    std::fprintf(stderr, "finn-darwin: unimplemented selector [%s %s]\n",
                 cls_name, sel ? sel : "<null>");
    if (std::getenv("FINN_DARWIN_UNIMPL_DEBUG")) {
        void* ra = __builtin_return_address(0);
        std::uintptr_t guest_va = reinterpret_cast<std::uintptr_t>(ra);
        {
            auto& state = rt();
            std::lock_guard<std::mutex> lk(state.mu);
            for (const auto& [preferred, host] : state.guest_images) {
                const std::uintptr_t r = reinterpret_cast<std::uintptr_t>(ra);
                if (r >= host && r < host + 0x10000000ull) {
                    guest_va = preferred + (r - host);
                }
            }
        }
        std::uint64_t words[6] = {};
        if (self_ok && finn_guest_range_is_mapped(self, sizeof(words))) {
            std::memcpy(words, self, sizeof(words));
        }
        const char* isa_name = "?";
        void* isa_candidate = nullptr;
        if (self && finn_guest_range_is_mapped(self, sizeof(void*))) {
            std::memcpy(&isa_candidate, self, sizeof(void*));
            auto& state = rt();
            std::lock_guard<std::mutex> lk(state.mu);
            for (ObjcClass* c : state.owned_classes) {
                if (reinterpret_cast<void*>(c) == isa_candidate) isa_name = c->name.c_str();
            }
            if (auto it = state.mach_class_map.find(isa_candidate);
                it != state.mach_class_map.end()) {
                isa_name = it->second->name.c_str();
            }
        }
        std::fprintf(stderr,
                     "finn-darwin[unimpl-debug]: self=%p isa=%p(%s) caller_guest_va=0x%llx caller=%p "
                     "qwords=[%llx %llx %llx %llx %llx %llx]\n",
                     (void*)self, isa_candidate, isa_name,
                     static_cast<unsigned long long>(guest_va), ra,
                     (unsigned long long)words[0], (unsigned long long)words[1],
                     (unsigned long long)words[2], (unsigned long long)words[3],
                     (unsigned long long)words[4], (unsigned long long)words[5]);
    }
    return nullptr;
}

}  // namespace

extern "C" {

ObjcImp finn_objc_lookup_imp(ObjcId self, ObjcSel sel) {
    if (!self || !sel) return nullptr;
    auto& state = rt();
    // Validate selector and receiver before any dereference: guest code
    // (usually inside blocks whose captures were copied) can reach
    // objc_msgSend with a corrupted self/sel pair — e.g. selector bytes
    // being passed as the object — which used to walk a garbage isa chain
    // and segfault inside strcmp. A bogus pair degrades to the
    // unimplemented-selector sentinel instead.
    {
        std::lock_guard<std::mutex> lk(state.mu);
        const bool sel_interned = state.interned_sels.count(sel) != 0;
        bool sel_ok = sel_interned;
        if (!sel_ok && guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(sel))) {
            sel_ok = true;
            for (int i = 0; i < 512; ++i) {
                const char c = sel[i];
                if (c == '\0') break;
                const bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                                  (c >= '0' && c <= '9') || c == '_' || c == ':' ||
                                  c == '$';
                if (!ok) {
                    sel_ok = false;
                    break;
                }
                if (i == 511) sel_ok = false;
            }
        }
        const auto base = reinterpret_cast<void*>(
            reinterpret_cast<std::uintptr_t>(self) - sizeof(ObjcHeapHeader));
        const bool self_live = state.live_allocs.count(base) != 0;
        const bool self_mach =
            state.mach_class_map.count(reinterpret_cast<void*>(self)) != 0;
        const bool self_owned = std::find(state.owned_classes.begin(),
                                          state.owned_classes.end(),
                                          reinterpret_cast<ObjcClass*>(self)) !=
                                state.owned_classes.end();
        bool self_isa_known = false;
        if (!self_owned && !self_live && !self_mach &&
            guest_pointer_is_mapped(reinterpret_cast<std::uintptr_t>(self))) {
            // Only dereference self when it is provably a live allocation,
            // a Mach-O class, or inside a mapped guest image (static guest
            // structs such as CFString literals). A freed heap pointer
            // must never be read here.
            bool in_guest_image = false;
            for (const auto& [preferred, host] : state.guest_images) {
                (void)preferred;
                const std::uintptr_t s = reinterpret_cast<std::uintptr_t>(self);
                if (s >= host && s < host + 0x10000000ull) in_guest_image = true;
            }
            // Guest stack blocks (and other mapped non-heap receivers whose
            // isa is a known class) are also safe to probe: the address is
            // mapped and is not a freed heap allocation.
            const auto self_base = reinterpret_cast<void*>(
                reinterpret_cast<std::uintptr_t>(self) - sizeof(ObjcHeapHeader));
            const bool not_freed = state.freed_allocs.count(self_base) == 0;
            if (in_guest_image || not_freed) {
                void* isa = *reinterpret_cast<void**>(self);
                self_isa_known =
                    std::find(state.owned_classes.begin(), state.owned_classes.end(),
                              reinterpret_cast<ObjcClass*>(isa)) !=
                        state.owned_classes.end() ||
                    state.mach_class_map.count(isa) != 0;
                if (!self_isa_known) {
                    for (const auto& [mach_ptr, realized] : state.mach_class_map) {
                        (void)mach_ptr;
                        if (reinterpret_cast<void*>(realized) == isa ||
                            reinterpret_cast<void*>(realized->isa) == isa) {
                            self_isa_known = true;
                            break;
                        }
                    }
                }
            }
        }
        if (!sel_ok || (!self_live && !self_mach && !self_owned && !self_isa_known)) {
            if (std::getenv("FINN_DARWIN_MSGDEBUG")) {
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wframe-address"
                void* ra0 = __builtin_return_address(0);
                void* ra1 = __builtin_return_address(1);
                void* ra2 = __builtin_return_address(2);
#pragma GCC diagnostic pop
                auto describe = [](void* ra, const char*& sym, unsigned long long& off) {
                    Dl_info info{};
                    sym = "?";
                    off = 0;
                    if (ra && dladdr(ra, &info) && info.dli_sname) {
                        sym = info.dli_sname;
                        off = static_cast<unsigned long long>(
                            reinterpret_cast<std::uintptr_t>(ra) -
                            reinterpret_cast<std::uintptr_t>(info.dli_fbase));
                    }
                };
                const char *s0, *s1, *s2;
                unsigned long long o0, o1, o2;
                describe(ra0, s0, o0);
                describe(ra1, s1, o1);
                describe(ra2, s2, o2);
                void* ra2_base = nullptr;
                {
                    Dl_info info{};
                    if (ra2 && dladdr(ra2, &info)) ra2_base = info.dli_fbase;
                }
                std::fprintf(stderr,
                             "finn-darwin[msg-debug]: bogus msgSend self=%p sel=%p (%s) sel_text=%.48s at %s+%llu <- %s+%llu <- %s+%llu ra2=%p fbase=%p\n",
                             (void*)self, (void*)sel,
                             sel_interned ? "interned" : "not-interned",
                             sel_ok ? sel : "?", s0, o0, s1, o1, s2, o2, ra2, ra2_base);
            }
            return reinterpret_cast<ObjcImp>(&shim_unimplemented_sel);
        }
    }
    // Handle direct class messages sent to a raw Mach-O class_t pointer
    ObjcClass* cls = nullptr;
    if (auto it = state.mach_class_map.find(self); it != state.mach_class_map.end()) {
        cls = it->second->isa;
    } else {
        cls = self->isa;
    }
    if (!cls) return nullptr;
    // Fast pointer lookup first (selectors are interned), with strcmp fallback
    std::lock_guard<std::mutex> lock(state.methods_mu);
    for (ObjcClass* cur = cls; cur != nullptr; cur = cur->superclass) {
        if (auto it = cur->methods.find(sel); it != cur->methods.end()) {
            if (std::getenv("FINN_DARWIN_VIEW_DEBUG") && sel &&
                std::strcmp(sel, "view") == 0) {
                std::fprintf(stderr,
                             "finn-darwin[view-debug]: self=%p isa=%s found_in=%s imp=%p\n",
                             (void*)self, cls->name.c_str(), cur->name.c_str(),
                             (void*)it->second);
            }
            return it->second;
        }
        for (const auto& [k, imp] : cur->methods) {
            if (std::strcmp(k, sel) == 0) {
                if (std::getenv("FINN_DARWIN_VIEW_DEBUG") && sel &&
                    std::strcmp(sel, "view") == 0) {
                    std::fprintf(stderr,
                                 "finn-darwin[view-debug]: self=%p isa=%s found_in=%s imp=%p (strcmp)\n",
                                 (void*)self, cls->name.c_str(), cur->name.c_str(),
                                 (void*)imp);
                }
                return imp;
            }
        }
    }
    return reinterpret_cast<ObjcImp>(&shim_unimplemented_sel);
}

ObjcImp finn_objc_lookup_super_imp(ObjcSuper* super_info, ObjcSel sel) {
    if (!super_info || !super_info->receiver || !sel) return nullptr;
    std::lock_guard<std::mutex> lock(rt().methods_mu);
    ObjcClass* cls = super_info->current_class ? super_info->current_class->superclass : nullptr;
    for (ObjcClass* cur = cls; cur != nullptr; cur = cur->superclass) {
        if (auto it = cur->methods.find(sel); it != cur->methods.end()) {
            return it->second;
        }
        for (const auto& [k, imp] : cur->methods) {
            if (std::strcmp(k, sel) == 0) return imp;
        }
    }
    return reinterpret_cast<ObjcImp>(&shim_unimplemented_sel);
}

#if defined(__x86_64__)
ObjcImp finn_objc_lookup_stret_imp(void* receiver, ObjcSel sel, int super) {
    const auto imp = super ? finn_objc_lookup_super_imp(static_cast<ObjcSuper*>(receiver), sel)
                           : finn_objc_lookup_imp(static_cast<ObjcId>(receiver), sel);
    // The usual missing-method handler expects self in rdi. Tail-calling
    // it here would treat the result buffer as a receiver.
    if (imp == reinterpret_cast<ObjcImp>(&shim_unimplemented_sel)) {
        std::fputs("finn-darwin: unimplemented structure-returning selector\n", stderr);
        return nullptr;
    }
    return imp;
}
#endif

}  // extern "C"

void init_objc_runtime() {
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    state.initialized = true;
}

ObjcSel finn_sel_registerName(const char* name) {
    if (!name) return nullptr;
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    const std::string key(name);
    if (auto it = state.selectors.find(key); it != state.selectors.end()) {
        return it->second;
    }
    auto* owned = new std::string(key);
    state.owned_sel_strings.push_back(owned);
    state.selectors[key] = owned->c_str();
    state.interned_sels.insert(owned->c_str());
    return owned->c_str();
}

const char* finn_sel_getName(ObjcSel sel) {
    return sel ? sel : "";
}

ObjcClass* finn_objc_allocateClassPair(ObjcClass* super_cls, const char* name,
                                       std::size_t extra_bytes) {
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    if (auto it = state.classes.find(name); it != state.classes.end()) {
        return it->second;
    }

    auto* cls = new ObjcClass();
    auto* meta = new ObjcClass();
    cls->name = name ? name : "";
    cls->superclass = super_cls;
    cls->isa = meta;
    cls->instance_size =
        (super_cls ? super_cls->instance_size : sizeof(ObjcObject)) + extra_bytes;
    cls->is_meta = false;

    meta->name = cls->name + " (meta)";
    meta->superclass = super_cls ? super_cls->isa : cls;
    meta->isa = meta;
    meta->instance_size = sizeof(ObjcClass);
    meta->is_meta = true;

    state.owned_classes.push_back(cls);
    state.owned_classes.push_back(meta);
    return cls;
}

void finn_objc_registerClassPair(ObjcClass* cls) {
    if (!cls) return;
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    state.classes[cls->name] = cls;
}

ObjcClass* finn_objc_getClass(const char* name) {
    if (!name) return nullptr;
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    auto it = state.classes.find(name);
    return (it == state.classes.end()) ? nullptr : it->second;
}

ObjcClass* finn_objc_getMetaClass(const char* name) {
    ObjcClass* cls = finn_objc_getClass(name);
    return cls ? cls->isa : nullptr;
}

std::string finn_class_framework_path(ObjcClass* cls) {
    auto& state = rt();
    std::lock_guard<std::mutex> lock(state.mu);
    cls = resolve_class_ptr(cls);
    if (std::find(state.owned_classes.begin(), state.owned_classes.end(), cls) ==
        state.owned_classes.end()) return {};
    return cls->framework_path;
}

// Bindings box getters and unbox single-argument setters. The value
// type leads a getter signature and follows self and _cmd in a setter.
static char property_type(const char* types, bool getter) {
    if (!types) return 0;
    const auto addr = reinterpret_cast<std::uintptr_t>(types);
    if (!guest_pointer_is_mapped(addr) || !guest_pointer_is_mapped(addr + 31)) return 0;
    if (getter) return types[0];
    std::string_view encoded(types, strnlen(types, 32));
    for (const char part : {'v', '@', ':'}) {
        if (encoded.empty() || encoded.front() != part) return 0;
        encoded.remove_prefix(1);
        while (!encoded.empty() && encoded.front() >= '0' && encoded.front() <= '9')
            encoded.remove_prefix(1);
    }
    return encoded.empty() ? 0 : encoded.front();
}

char finn_objc_property_type(ObjcId obj, ObjcSel sel) {
    if (!obj || !sel) return 0;
    std::lock_guard<std::mutex> lock(rt().methods_mu);
    for (auto* c = obj->isa; c; c = c->superclass) {
        auto it = c->property_types.find(sel);
        if (it != c->property_types.end()) return it->second;
        if (c->methods.contains(sel)) break;
    }
    return 0;
}

bool finn_class_addMethod(ObjcClass* cls, ObjcSel sel, ObjcImp imp, const char* types) {
    if (!cls || !sel || !imp) return false;
    ObjcSel interned = finn_sel_registerName(sel);
    std::lock_guard<std::mutex> lock(rt().methods_mu);
    cls->methods[interned] = imp;
    const std::string_view name(interned);
    const auto colon = name.find(':');
    const bool getter = colon == std::string_view::npos;
    if (getter || (name.starts_with("set") && colon == name.size() - 1)) {
        if (auto type = property_type(types, getter)) cls->property_types[interned] = type;
        else cls->property_types.erase(interned);
    }
    return true;
}

bool finn_class_addClassMethod(ObjcClass* cls, ObjcSel sel, ObjcImp imp, const char* types) {
    if (!cls || !cls->isa) return false;
    return finn_class_addMethod(cls->isa, sel, imp, types);
}

ObjcClass* finn_object_getClass(ObjcId obj) {
    return obj ? obj->isa : nullptr;
}

bool finn_objc_isKindOfClass(ObjcId obj, ObjcClass* target) {
    target = resolve_class_ptr(target);
    if (!obj || !target) return false;
    for (ObjcClass* cur = obj->isa; cur != nullptr; cur = cur->superclass) {
        if (cur == target) return true;
    }
    return false;
}

bool finn_objc_respondsToSelector(ObjcId obj, ObjcSel sel) {
    if (!obj || !sel) return false;
    // Guests (and bridge code reading guest-layout ivar storage) can hand
    // us pointers that are not live objects at all — e.g. a field read at
    // a bridge-struct offset inside a guest-subclass instance whose real
    // ivar layout differs. Never walk the isa chain of a bogus pointer.
    {
        auto& state = rt();
        std::lock_guard<std::mutex> lk(state.mu);
        const auto base = reinterpret_cast<void*>(
            reinterpret_cast<std::uintptr_t>(obj) - sizeof(ObjcHeapHeader));
        const bool live = state.live_allocs.find(base) != state.live_allocs.end();
        const bool mach_class =
            state.mach_class_map.find(reinterpret_cast<void*>(obj)) != state.mach_class_map.end();
        const bool owned_class =
            std::find(state.owned_classes.begin(), state.owned_classes.end(),
                      reinterpret_cast<ObjcClass*>(obj)) != state.owned_classes.end();
        if (!live && !mach_class && !owned_class) return false;
    }
    return finn_class_instances_respond_to_selector(obj->isa, sel);
}

bool finn_class_instances_respond_to_selector(ObjcClass* cls, ObjcSel sel) {
    if (!cls || !sel) return false;
    std::lock_guard<std::mutex> lock(rt().methods_mu);
    for (ObjcClass* cur = cls; cur != nullptr; cur = cur->superclass) {
        if (cur->methods.find(sel) != cur->methods.end()) return true;
        for (const auto& [k, imp] : cur->methods) {
            (void)imp;
            if (std::strcmp(k, sel) == 0) return true;
        }
    }
    return false;
}

ObjcId finn_objc_alloc_object(ObjcClass* cls, std::size_t total_size) {
    // A class method can receive the image's class_t as self. Only its
    // realized class has the adjusted instance size and host method tables.
    cls = resolve_class_ptr(cls);
    if (!cls) return nullptr;
    const std::size_t body = std::max(total_size, cls->instance_size);
    const std::size_t alloc_size = sizeof(ObjcHeapHeader) + body;
    auto* raw = static_cast<std::uint8_t*>(std::calloc(1, alloc_size));
    if (!raw) return nullptr;
    auto* hdr = reinterpret_cast<ObjcHeapHeader*>(raw);
    hdr->magic = kObjcHeapMagic;
    hdr->refcount.store(1, std::memory_order_relaxed);
    auto* obj = reinterpret_cast<ObjcId>(raw + sizeof(ObjcHeapHeader));
    obj->isa = cls;
    {
        std::lock_guard<std::mutex> lk(rt().mu);
        rt().live_allocs.insert(raw);
        rt().freed_allocs.erase(raw);
    }
    if (std::getenv("FINN_DARWIN_ALLOC_DEBUG") &&
        (cls->name == "EventCenter" || cls->name == "MoCalendar" ||
         cls->name == "AgendaViewController" || cls->name == "ViewController")) {
        std::fprintf(stderr, "finn-darwin[alloc-debug]: %s alloc %p size=%zu\n",
                     cls->name.c_str(), (void*)obj, body);
    }
    return obj;
}

ObjcId* finn_objc_property_slot(ObjcId obj, std::ptrdiff_t offset) {
    if (offset <= 0 || !heap_header_of(obj)) return nullptr;
    const auto index = static_cast<std::size_t>(offset);
    // Only realized object ivars are eligible. A bad offset must never
    // overwrite the bridge's C++ fields, the isa or a guest scalar.
    for (auto* cls = obj->isa; cls; cls = cls->superclass) {
        if (index % alignof(ObjcId) || index + sizeof(ObjcId) > cls->instance_size) break;
        for (auto& [name, pos] : cls->object_ivars)
            if (pos == index)
                return reinterpret_cast<ObjcId*>(reinterpret_cast<std::uint8_t*>(obj) + index);
    }
    return nullptr;
}

ObjcId finn_block_copy(const void* block) {
    if (!finn_guest_range_is_mapped(block, sizeof(DarwinBlockLayout))) return nullptr;
    auto* src = static_cast<const DarwinBlockLayout*>(block);
    const auto& classes = block_classes();
    if (src->isa == classes.global || src->isa == classes.heap || (src->flags & kGlobalBlock))
        return finn_objc_retain(static_cast<ObjcId>(const_cast<void*>(block)));
    auto* descriptor = static_cast<const BlockDescriptor*>(src->descriptor);
    const bool helpers = (src->flags & kCopyDispose) != 0;
    const auto bytes = helpers ? sizeof(BlockDescriptor) : offsetof(BlockDescriptor, copy);
    if (!finn_guest_range_is_mapped(descriptor, bytes) ||
        descriptor->size < sizeof(*src) || descriptor->size > kMaxCaptureSize ||
        !finn_guest_range_is_mapped(block, descriptor->size)) return nullptr;
    auto obj = finn_objc_alloc_object(classes.heap, descriptor->size);
    if (!obj) return nullptr;
    auto* dst = reinterpret_cast<DarwinBlockLayout*>(obj);
    std::memcpy(dst, src, descriptor->size);
    dst->isa = classes.heap;
    if (helpers && descriptor->copy) descriptor->copy(dst, src);
    return obj;
}

ObjcId finn_objc_retain(ObjcId obj) {
    if (auto* hdr = heap_header_of(obj)) {
        hdr->refcount.fetch_add(1, std::memory_order_relaxed);
    }
    return obj;
}

ObjcId finn_objc_try_retain(ObjcId obj) {
    if (!obj) return nullptr;
    // A weak load can race the final release. Keep the storage pinned from
    // the live-set lookup through the conditional increment.
    auto* hdr = reinterpret_cast<ObjcHeapHeader*>(
        reinterpret_cast<std::uintptr_t>(obj) - sizeof(ObjcHeapHeader));
    std::lock_guard<std::mutex> lock(rt().mu);
    if (!rt().live_allocs.count(hdr)) return nullptr;
    auto count = hdr->refcount.load(std::memory_order_relaxed);
    while (count > 0 && count < INT64_MAX) {
        if (hdr->refcount.compare_exchange_weak(count, count + 1, std::memory_order_relaxed))
            return obj;
    }
    return nullptr;
}

void finn_objc_make_immortal(ObjcId obj) {
    if (auto* hdr = heap_header_of(obj)) {
        hdr->refcount.store(INT64_MAX / 2, std::memory_order_relaxed);
    }
}

void finn_objc_release(ObjcId obj) {
    auto* hdr = heap_header_of(obj);
    if (!hdr) return;
    if (hdr->refcount.fetch_sub(1, std::memory_order_acq_rel) == 1) {
        // A weak reference must read as nil after the last strong release.
        compat_weak_zero(obj);
        compat_release_properties(obj);
        forget_bindings(obj);
        // A guest subclass inherits its bridge superclass's storage. Each
        // bridge destructor owns the complete layout, so call only the nearest.
        for (auto* cls = obj->isa; cls; cls = cls->superclass) {
            if (!cls->cpp_destructor) continue;
            cls->cpp_destructor(obj);
            break;
        }
        hdr->magic = 0;
        {
            std::lock_guard<std::mutex> lk(rt().mu);
            rt().live_allocs.erase(hdr);
            if (rt().freed_allocs.size() > (1u << 20)) rt().freed_allocs.clear();
            rt().freed_allocs.insert(hdr);
        }
        std::free(hdr);
    }
}

ObjcId finn_objc_autorelease(ObjcId obj) {
    if (!obj) return nullptr;
    if (!g_autorelease_pools.empty()) {
        g_autorelease_pools.back().push_back(obj);
    }
    return obj;
}

void* finn_objc_autoreleasePoolPush() {
    g_autorelease_pools.emplace_back();
    return reinterpret_cast<void*>(g_autorelease_pools.size());
}

void finn_objc_autoreleasePoolPop(void* token) {
    const std::size_t target_depth = reinterpret_cast<std::size_t>(token);
    while (!g_autorelease_pools.empty() && g_autorelease_pools.size() >= target_depth) {
        auto pool = std::move(g_autorelease_pools.back());
        g_autorelease_pools.pop_back();
        for (auto it = pool.rbegin(); it != pool.rend(); ++it) {
            finn_objc_release(*it);
        }
        if (target_depth == 0) break;
    }
}

void set_cfstring_constant_class(ObjcClass* cls) {
    rt().cfstring_class = cls;
}

ObjcClass* get_cfstring_constant_class() {
    return rt().cfstring_class;
}

void* get_or_create_msgsend_stub(std::string_view selector_name) {
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    const std::string key(selector_name);
    if (auto it = state.msgsend_stubs.find(key); it != state.msgsend_stubs.end()) {
        return it->second;
    }

    // Intern selector without deadlocking on state.mu
    const char* sel_ptr = nullptr;
    if (auto sit = state.selectors.find(key); sit != state.selectors.end()) {
        sel_ptr = sit->second;
    } else {
        auto* owned = new std::string(key);
        state.owned_sel_strings.push_back(owned);
        state.selectors[key] = owned->c_str();
        state.interned_sels.insert(owned->c_str());
        sel_ptr = owned->c_str();
    }

    constexpr std::size_t kStubBytes = 32;
    if (!state.stub_page || state.stub_used + kStubBytes > state.stub_cap) {
        const std::size_t page = static_cast<std::size_t>(::sysconf(_SC_PAGESIZE));
        const std::size_t cap = std::max<std::size_t>(page, 16384);
        int flags = MAP_PRIVATE | MAP_ANON;
#if defined(__APPLE__) && defined(MAP_JIT)
        flags |= MAP_JIT;
#endif
        void* mem = ::mmap(nullptr, cap, PROT_READ | PROT_WRITE | PROT_EXEC, flags, -1, 0);
        if (mem == MAP_FAILED) return nullptr;
        state.stub_page = static_cast<std::uint8_t*>(mem);
        state.stub_used = 0;
        state.stub_cap = cap;
    }

    std::uint8_t* dst = state.stub_page + state.stub_used;
    state.stub_used += kStubBytes;

#if defined(__APPLE__) && defined(__aarch64__)
    ::pthread_jit_write_protect_np(0);
#endif

    const std::uintptr_t sel_u = reinterpret_cast<std::uintptr_t>(sel_ptr);
    const std::uintptr_t msg_u = reinterpret_cast<std::uintptr_t>(&finn_objc_msgSend);

#if defined(__aarch64__)
    const std::uint32_t insns[4] = {
        0x58000081u,  // ldr x1, [pc, #16]
        0x580000b0u,  // ldr x16, [pc, #20]
        0xd61f0200u,  // br x16
        0xd503201fu,  // nop
    };
    std::memcpy(dst, insns, sizeof(insns));
    std::memcpy(dst + 16, &sel_u, sizeof(sel_u));
    std::memcpy(dst + 24, &msg_u, sizeof(msg_u));
#elif defined(__x86_64__)
    dst[0] = 0x48;
    dst[1] = 0xbe;  // movabs imm64, %rsi
    std::memcpy(dst + 2, &sel_u, sizeof(sel_u));
    dst[10] = 0x49;
    dst[11] = 0xbb;  // movabs imm64, %r11
    std::memcpy(dst + 12, &msg_u, sizeof(msg_u));
    dst[20] = 0x41;
    dst[21] = 0xff;
    dst[22] = 0xe3;  // jmp *%r11
    dst[23] = 0x90;  // nop
#endif

#if defined(__APPLE__) && defined(__aarch64__)
    ::pthread_jit_write_protect_np(1);
    ::sys_icache_invalidate(dst, kStubBytes);
#else
    __builtin___clear_cache(reinterpret_cast<char*>(dst),
                            reinterpret_cast<char*>(dst + kStubBytes));
#endif

    state.msgsend_stubs[key] = dst;
    return dst;
}

bool finn_guest_range_is_mapped(const void* ptr, std::size_t len) {
    if (!ptr || len == 0) return false;
    const auto first = reinterpret_cast<std::uintptr_t>(ptr);
    const auto last = first + len - 1;
    if (last < first) return false;
    return guest_pointer_is_mapped(first) && guest_pointer_is_mapped(last);
}

bool finn_guest_pointer_in_image(const void* ptr) {
    if (!ptr) return false;
    const auto p = reinterpret_cast<std::uintptr_t>(ptr);
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    for (const auto& [preferred, host] : state.guest_images) {
        (void)preferred;
        if (p >= host && p < host + 0x10000000ull) return true;
    }
    return false;
}

void finn_register_guest_image(std::uintptr_t host_base, std::uintptr_t preferred_base) {
    if (!host_base || !preferred_base) return;
    auto& state = rt();
    std::lock_guard<std::mutex> lk(state.mu);
    // Latest image wins for a preferred base: sequential loads in one
    // process reuse 0x100000000, and stale entries would mis-rebase.
    state.guest_images.erase(
        std::remove_if(state.guest_images.begin(), state.guest_images.end(),
                       [&](const auto& e) { return e.first == preferred_base; }),
        state.guest_images.end());
    state.guest_images.emplace_back(preferred_base, host_base);
}

void realize_objc_sections(const ObjcImageSections& sections,
                           const std::unordered_map<std::string, void*>&) {
    // Slot values in classlist/classrefs/superrefs may still be unrebased
    // guest VAs (preferred base space) for same-image classes. Resolve
    // those through the guest-image registry when the straight lookup
    // only yields the placeholder class.
    auto lookup_with_rebase = [](std::uintptr_t value) -> ObjcClass* {
        ObjcClass* resolved = lookup_or_realize_mach_class(value);
        const std::uintptr_t rebased = rebase_guest_va(value);
        if (rebased != value) {
            ObjcClass* r2 = lookup_or_realize_mach_class(rebased);
            if (r2 && r2->name != "UnnamedMachClass" &&
                (!resolved || resolved->name == "UnnamedMachClass")) {
                return r2;
            }
        }
        return resolved;
    };
    // 1. Intern every selector reference in __DATA,__objc_selrefs
    if (sections.selrefs.addr && sections.selrefs.size >= sizeof(void*)) {
        const std::size_t count = sections.selrefs.size / sizeof(void*);
        auto* slots = reinterpret_cast<const char**>(sections.selrefs.addr);
        for (std::size_t i = 0; i < count; ++i) {
            if (slots[i]) slots[i] = finn_sel_registerName(slots[i]);
        }
    }

    // 2. Realize every Mach-O class in __DATA,__objc_classlist
    if (sections.classlist.addr && sections.classlist.size >= sizeof(void*)) {
        const std::size_t count = sections.classlist.size / sizeof(void*);
        auto* slots = reinterpret_cast<std::uintptr_t*>(sections.classlist.addr);
        for (std::size_t i = 0; i < count; ++i) {
            if (!slots[i]) continue;
            if (auto* cls = lookup_with_rebase(slots[i]))
                cls->framework_path = sections.framework_path;
        }
    }

    // 3. Patch __DATA,__objc_classrefs and __objc_superrefs to FinnOS ObjcClass*
    auto patch_class_refs = [&lookup_with_rebase](ObjcSectionSpan span) {
        if (!span.addr || span.size < sizeof(void*)) return;
        const std::size_t count = span.size / sizeof(void*);
        auto* slots = reinterpret_cast<std::uintptr_t*>(span.addr);
        for (std::size_t i = 0; i < count; ++i) {
            if (slots[i] == 0) continue;
            if (ObjcClass* resolved = lookup_with_rebase(slots[i])) {
                slots[i] = reinterpret_cast<std::uintptr_t>(resolved);
            }
        }
    };
    patch_class_refs(sections.classrefs);
    patch_class_refs(sections.superrefs);

    // 4. Attach categories in __DATA,__objc_catlist
    if (sections.catlist.addr && sections.catlist.size >= sizeof(void*)) {
        const std::size_t count = sections.catlist.size / sizeof(void*);
        auto* slots = reinterpret_cast<std::uintptr_t*>(sections.catlist.addr);
        for (std::size_t i = 0; i < count; ++i) {
            if (!slots[i]) continue;
            const auto* cat = reinterpret_cast<const MachObjcCategory*>(slots[i]);
            if (ObjcClass* target = lookup_with_rebase(cat->cls)) {
                import_mach_method_list(target, cat->instance_methods);
                import_mach_method_list(target->isa, cat->class_methods);
            }
        }
    }

    // 5. Patch constant NSString literals in __DATA,__cfstring
    if (sections.cfstring.addr &&
        sections.cfstring.size >= sizeof(DarwinCFStringLiteral) &&
        get_cfstring_constant_class() != nullptr) {
        const std::size_t count = sections.cfstring.size / sizeof(DarwinCFStringLiteral);
        auto* lits = reinterpret_cast<DarwinCFStringLiteral*>(sections.cfstring.addr);
        for (std::size_t i = 0; i < count; ++i) {
            lits[i].isa = get_cfstring_constant_class();
        }
    }
}

void* resolve_objc_dynamic_symbol(std::string_view sym_name) {
    // Modern Xcode 14+ msgSend stubs: _objc_msgSend$<selector>
    constexpr std::string_view kStubPrefix = "_objc_msgSend$";
    if (sym_name.rfind(kStubPrefix, 0) == 0) {
        return get_or_create_msgsend_stub(sym_name.substr(kStubPrefix.size()));
    }
    // Objective-C class symbols: _OBJC_CLASS_$_<Name> / _OBJC_METACLASS_$_<Name>
    constexpr std::string_view kClsPrefix = "_OBJC_CLASS_$_";
    if (sym_name.rfind(kClsPrefix, 0) == 0) {
        const std::string cname(sym_name.substr(kClsPrefix.size()));
        return finn_objc_getClass(cname.c_str());
    }
    constexpr std::string_view kMetaPrefix = "_OBJC_METACLASS_$_";
    if (sym_name.rfind(kMetaPrefix, 0) == 0) {
        const std::string cname(sym_name.substr(kMetaPrefix.size()));
        return finn_objc_getMetaClass(cname.c_str());
    }
    return nullptr;
}

void register_objc_symbols(std::unordered_map<std::string, void*>* table) {
    auto add = [&](const char* name, auto ptr) {
        void* raw = nullptr;
        static_assert(sizeof(raw) == sizeof(ptr));
        std::memcpy(&raw, &ptr, sizeof(raw));
        (*table)[name] = raw;
    };

    add("_objc_msgSend", &finn_objc_msgSend);
    add("_objc_msgSendSuper2", &finn_objc_msgSendSuper2);
#if defined(__x86_64__)
    add("_objc_msgSend_fpret", &finn_objc_msgSend_fpret);
    add("_objc_msgSend_stret", &finn_objc_msgSend_stret);
    add("_objc_msgSendSuper2_stret", &finn_objc_msgSendSuper2_stret);
#endif
    add("_objc_alloc", &shim_objc_alloc);
    add("_objc_alloc_init", &shim_objc_alloc_init);
    add("_objc_allocWithZone", &shim_objc_allocWithZone);
    add("_objc_opt_new", &shim_objc_opt_new);
    add("_objc_opt_self", &shim_objc_opt_self);
    add("_objc_opt_class", &shim_objc_opt_class);
    add("_objc_opt_isKindOfClass", &shim_objc_opt_isKindOfClass);
    add("_objc_opt_respondsToSelector", &shim_objc_opt_respondsToSelector);
    add("_objc_retain", &finn_objc_retain);
    add("_objc_release", &finn_objc_release);
    add("_objc_autorelease", &finn_objc_autorelease);
    add("_objc_autoreleaseReturnValue", &shim_objc_autoreleaseReturnValue);
    add("_objc_retainAutoreleasedReturnValue", &shim_objc_retainAutoreleasedReturnValue);
    add("_objc_retainAutorelease", &shim_objc_retainAutorelease);
    add("_objc_retainAutoreleaseReturnValue", &shim_objc_retainAutoreleaseReturnValue);
    add("_objc_claimAutoreleasedReturnValue", &shim_objc_retainAutoreleasedReturnValue);
    add("_objc_unsafeClaimAutoreleasedReturnValue", &shim_objc_retainAutoreleasedReturnValue);
    add("_objc_storeStrong", &shim_objc_storeStrong);
    add("_objc_initWeak", &shim_objc_initWeak);
    add("_objc_storeWeak", &compat_weak_store);
    add("_objc_loadWeakRetained", &shim_objc_loadWeakRetained);
    add("_objc_destroyWeak", &shim_objc_destroyWeak);
    add("_objc_autoreleasePoolPush", &finn_objc_autoreleasePoolPush);
    add("_objc_autoreleasePoolPop", &finn_objc_autoreleasePoolPop);
    add("_objc_enumerationMutation", &shim_objc_enumerationMutation);
    add("_objc_exception_throw", &shim_objc_exception_throw);
    add("_objc_getClass", &finn_objc_getClass);
    add("_objc_lookUpClass", &finn_objc_getClass);
    add("_objc_getMetaClass", &finn_objc_getMetaClass);
    add("_objc_allocateClassPair", &finn_objc_allocateClassPair);
    add("_objc_registerClassPair", &finn_objc_registerClassPair);
    add("_class_addMethod", &finn_class_addMethod);
    add("_class_getInstanceMethod", &shim_class_getInstanceMethod);
    add("_method_exchangeImplementations", &shim_method_exchangeImplementations);
    add("_class_getName", &shim_class_getName);
    add("_class_getSuperclass", &shim_class_getSuperclass);
    add("_object_getClass", &finn_object_getClass);
    add("_sel_registerName", &finn_sel_registerName);
    add("_sel_getName", &finn_sel_getName);

    // Blocks runtime & ObjC static class cache symbols
    add("__objc_empty_cache", &g_objc_empty_cache);
    add("__objc_empty_vtable", &g_objc_empty_vtable);
    add("__NSConcreteGlobalBlock", block_classes().global);
    add("__NSConcreteStackBlock", block_classes().stack);
    add("__NSConcreteMallocBlock", block_classes().heap);
    add("__Block_copy", &shim_block_copy);
    add("__Block_release", &shim_block_release);
    add("__Block_object_assign", &shim_block_object_assign);
    add("__Block_object_dispose", &shim_block_object_dispose);
}

}  // namespace finn::darwin
