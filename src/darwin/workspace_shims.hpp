// Clean-room workspace, status-item and block-bridge shims for finn-darwin.
//
// Itsycal 0.29.0 is an Objective-C menu-bar app. Two things have to be real for
// it to launch from /Applications:
//
// 1. Both ARC and -copy need the runtime's block classes. Registering the
//    Objective-C methods here lets a copied block receive ordinary messages.
// 2. The startup path needs NSStatusBar/NSStatusItem, NSWorkspace and the
//    user's local date. The menu-bar title is taken from the system clock via
//    localtime_r/strftime; no calendar data is invented.

#ifndef FINN_DARWIN_WORKSPACE_SHIMS_HPP
#define FINN_DARWIN_WORKSPACE_SHIMS_HPP

#include <string>
#include <unordered_map>

namespace finn::darwin {

// Workspace and status-item symbols also supply the methods on the three
// concrete block classes used by the Objective-C runtime.
void register_workspace_shims(std::unordered_map<std::string, void*>* symbols);

// Host-side harness: checks the block-class bridge, real local date formatting
// and status-item lifetime rules without needing a display or a Mach-O.
bool workspace_shims_self_test();

}  // namespace finn::darwin

#endif  // FINN_DARWIN_WORKSPACE_SHIMS_HPP
