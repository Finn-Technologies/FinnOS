// Real C/Objective-C ABI shims shared by downloaded macOS apps for symbols
// exported by Foundation, AppKit, libobjc, libdispatch, libc++ and libc.
//
// Every entry here has an actual implementation: Foundation geometry is
// computed, NSString constants are real string objects, associated objects and
// weak references have a backing store, libdispatch semaphores block and wake,
// and the libc++/unwinder entries bind to the host Itanium ABI. Symbols that
// cannot be implemented truthfully are deliberately absent so diagnose keeps
// reporting them.

#ifndef FINN_DARWIN_COMPAT_SYMBOLS_HPP
#define FINN_DARWIN_COMPAT_SYMBOLS_HPP

#include <string>
#include <unordered_map>

namespace finn::darwin {

// Creates constant NSString objects. Safe to call more than once.
void init_compat_symbols();

// Populates the loader symbol table with the shims above.
void register_compat_symbols(std::unordered_map<std::string, void*>* table);

// Both the guest ABI and AppKit delegates need to forget a previous target
// before the same weak slot can be reassigned or destroyed.
struct ObjcObject;
struct DispatchSemaphore;
ObjcObject* compat_weak_store(ObjcObject** slot, ObjcObject* object);
ObjcObject* compat_weak_load(ObjcObject** slot, ObjcObject* (*try_retain)(ObjcObject*),
                            bool take = false);
ObjcObject** compat_weak_transfer(ObjcObject** dest, ObjcObject** source, bool init, bool take);
void compat_weak_zero(ObjcObject* object);
void compat_release_properties(ObjcObject* object);

// Releases a semaphore created by dispatch_semaphore_create. libdispatch has
// no exported destroy symbol; guests rely on ARC-style ownership, but callers
// that create a semaphore directly need a real way to free it.
void dispatch_semaphore_release(void* semaphore);

// Test/diagnostic helper: true when the named (Mach-O, underscore-prefixed)
// symbol is provided by this module.
bool compat_has_symbol(const std::string& macho_symbol);

}  // namespace finn::darwin

#endif
