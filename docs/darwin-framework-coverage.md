# `finn-darwin` framework coverage

This page records what the clean-room macOS runtime in `src/darwin/` actually
provides, and how it reports what it does not. It is the detail behind the
"Incomplete macOS framework coverage" entry in
[`docs/architecture.md`](architecture.md#what-is-not-here-yet).

The rule is the one in [`AGENTS.md`](../AGENTS.md): a missing capability is
reported as missing. `finn-darwin` never installs a plausible-looking stub for
an unimplemented framework, and never lets a binary that needs one start as if
it worked.

## What runs today

The loader executes unmodified 64-bit Mach-O (thin or Universal) on a matching
CPU. Missing optional imports remain null for both chained fixups and
classic bind records. A guest can check them and use its own fallback.
Missing required imports still fail diagnosis and normal launch.
On x86-64 the Objective-C dispatcher handles the extra return buffer
for large structures such as view frames, including calls to a superclass.
The legacy 64-bit `fts_open`, `fts_read` and `fts_close` entries support
unsorted file tree walks, including the Intel `$INODE64` imports. Visitors
receive full access paths without changing the process working directory.
Custom sort callbacks and platform-specific options return an error.
`statfs` translates capacity, inode counts and common mount flags. Linux
leaves Darwin mount names and filesystem type numbers unset.

On top of `libSystem`, `libobjc` and the Objective-C message-send assembly,
these framework surfaces are real:

- **Foundation / CoreFoundation**: strings, arrays, dictionaries, numbers,
  data, dates, JSON, file management, user defaults, URLs, bundles, process
  info, run loop, error objects, notification center and the common `CF*`
  C APIs.
- **Foundation additions in this slice**:
  - `NSFileManager` can list the immediate children of a file URL and
    skip hidden names. Entries keep their full paths, including escaped
    UTF-8 and reserved URL characters. Missing folders return an error.
    Resource-key prefetch and relative-path result URLs are unsupported.
  - Constant strings embedded in Mach-O images support eight-bit and
    UTF-16 storage, including surrogate pairs. Invalid pairs produce U+FFFD.
  - `NSData` supports Base64 string and data conversion, 64- and 76-column
    wrapping, and the option to ignore unknown characters. Incomplete
    groups and misplaced padding return nil. The CoreFoundation bundle keys
    include `kCFBundleExecutableKey`.
  - `NSAttributedString` / `NSMutableAttributedString`: `initWithString:`,
    `initWithString:attributes:`, `string`, `length`,
    `attributesAtIndex:effectiveRange:`, `attributedSubstringFromRange:`,
    `isEqualToAttributedString:`, `addAttribute:value:range:`,
    `addAttributes:range:`, `setAttributes:range:`, `removeAttribute:range:`,
    `replaceCharactersInRange:withString:`, `deleteCharactersInRange:` and
    `appendAttributedString:`. Attribute dictionaries are stored per UTF-16
    code unit. String lengths, search results, substrings and attributed
    edits use those same offsets. Effective ranges follow adjacent runs.
  - `NSDateFormatter` uses the system ICU library when available. Its
    explicit patterns, parsing, month names, weekday names and
    `dateFormatFromTemplate:options:locale:` (options zero) follow the
    selected locale. `NSLocale` accepts a locale identifier and exposes
    the language and country codes. The runtime uses the desktop time
    zone. Builds without ICU keep the local `strftime` and `strptime`
    subset for explicit dates (`yyyy`, `yy`, `MMMM`, `MMM`, `MM`, `dd`,
    `HH`, `hh`, `mm`, `ss`, `EEEE`, `EEE`, `a` and single-letter forms)
    and use the process locale for symbol arrays.
  - `NSCalendar` / `NSDateComponents`: `currentCalendar`,
    `calendarWithIdentifier:` (Gregorian only), `calendarIdentifier`,
    `component:fromDate:`, `components:fromDate:`, `dateFromComponents:`,
    `startOfDayForDate:`, `dateByAddingUnit:value:toDate:options:` and component
    getters/setters. The calendar uses local civil time. Adding a day
    preserves the wall-clock time across offset changes when that time
    exists. Adding months or years clamps to the last day of the destination
    month. The plain `NSDate` description still shows UTC.
    Unsupported calendar identifiers and units return `nil` rather than
    quietly behaving like a Gregorian calendar.
  - `NSNotificationCenter`: `defaultCenter`, `addObserver:selector:name:object:`,
    `removeObserver:`, `removeObserver:name:object:`,
    `postNotificationName:object:userInfo:` and `postNotification:`, plus
    `NSNotification` accessors (`name`, `object`, `userInfo`) and
    `notificationWithName:object:userInfo:`. Posted notifications are
    autoreleased, so an observer may keep one. The block form returns a
    distinct removal token for each registration. An observer can remove
    itself during delivery. A nil queue delivers on the posting thread.
    The main queue delivers on the main thread, with a running AppKit event
    loop required for posts from a worker. Launch, user edits in text
    fields and text views, and window close post to the default center.
    The delegate and observers receive the same notification object with
    its sender. Programmatic text replacement leaves edit listeners idle.
  - `NSSearchPathForDirectoriesInDomains`, `NSHomeDirectory` and
    `NSTemporaryDirectory`. User-domain paths are mapped onto `$HOME` and the
    XDG cache/data directories; system-domain paths use the conventional
    `/Applications` and `/Library` trees. Unsupported directory constants
    yield an empty array, never an invented path.
  - Exported string constants: `NSFontAttributeName`,
    `NSForegroundColorAttributeName`, `NSBackgroundColorAttributeName`,
    `NSUnderlineStyleAttributeName` and `NSCalendarIdentifierGregorian`.
- **CoreGraphics / QuartzCore**: RGBA8 bitmap contexts, drawing primitives,
  `CGRect` geometry and `CALayer`. Both `CGRectDivide` and `NSDivideRect`
  split from any of the four edges and cap oversized slices at the rectangle
  bounds. Core Graphics clamps negative amounts to zero. Foundation keeps
  the signed amount.
- **AppKit-on-Qt6**: windows, menus, buttons, text fields/views, scroll views,
  sliders, progress indicators, panels, timers, pasteboard and workspace.
  Selector-based `NSTimer` instances expose a mutable `fireDate`. The Qt
  event loop keeps a scheduled timer alive until it fires once or the
  app invalidates it. Repeating callbacks skip missed intervals, and
  manual firing preserves the scheduled deadline of a repeating timer.
  `NSAlert` presents the guest's button titles and enabled states. Blocking
  alerts return the selected button's index plus 1000. Window-modal alerts
  return to the caller immediately and deliver that result to a copied
  completion block on dismissal. They appear as Qt dialogs. A headless
  build cannot present a sheet.
  Programmatic views created with `new` run the subclass's `initWithFrame:`
  with a zero frame. Subviews honor a flipped parent. Text fields support
  integer values, text color, alignment and fonts. The class factories for
  labels and editable fields preserve guest subclasses. Editing a field
  updates its binding and notifies the delegate. A placeholder remains
  separate from the edited string. Labels can receive guest mouse events.
  Compiled nibs encode
  center as 1 and right as 2. Intel AppKit calls reverse those two values.
  The runtime translates at the nib boundary. AppKit's variable binding
  dictionary receives the first named object and trailing variadic objects
  using the guest calling convention. Unhiding the app preserves individually
  hidden windows.
- **Older Cocoa applications** can look up and exchange Objective-C method
  implementations and use the light font weight. The filename extension
  lookup covers 14 common extensions including calendar files. The keyed
  unarchiver accepts Foundation strings, numbers and data plus an explicitly
  requested secure class with integer or Boolean fields. It rejects nested
  custom objects, invalid references and mismatched classes with an error.
  The binary plist reader limits the expanded graph to one million values
  and 64 MiB of data and string storage charged at up to three bytes per
  UTF-16 unit. `NSUserDefaults` reads existing dictionary files and can
  now persist top-level `NSData` preferences. Files containing data use a
  tagged array with separate dictionaries for ordinary values and Base64
  data. Nested binary values remain unsupported. Registered defaults
  stay in memory, supply missing keys and reappear when a saved override
  is removed. `NSUserDefaultsController.values` exposes the same store.
  Changes notify observers and bound properties. Guest method encodings
  determine when to box or unbox Boolean, integer and floating-point values.
  Checkboxes, text fields and popup buttons can read bound values and
  write user edits back to preferences. The bridge understands negative
  Boolean bindings, explicit transformers, a no-selection placeholder
  and two independent enable conditions. A missing binding source
  disables the control. Preference storage alone does not supply the
  guest's login items, update service, audio or window positioning.
- **Framework metadata** comes from the framework containing the requested
  Mach-O class, including the framework's own Info.plist, bundle identifier
  and strings directory. `NSProcessInfo`, the Swift standard library
  and the libSystem product-version query share one compatibility version.
  Locale country codes accept language, script and region tags. File
  display names use the last path component, without Finder localization.
- **Thread identity** uses the process main thread for `NSThread` and
  `pthread_main_np`. Each worker has a stable `currentThread` object.
  Initializing another loader on a worker leaves the main thread unchanged.
  `sleepForTimeInterval:` suspends the calling thread.
- **Core Swift ABI**: `HeapObject` allocation, ARC retain/release (including
  `_n`, unknown-object and bridged forms), exclusivity markers, `swift_once`,
  slow allocation and ObjC class interop. Repeated loads in one process\n  share the same built-in type metadata and witnesses.
  The separate SwiftObject root supports Objective-C class lookup,
  instance and class introspection, identity, retain and release. Full
  Swift class layout and dynamic dispatch remain incomplete. The Foundation bridge reads
  indirect results and projected receivers from the guest registers
  (`rax` and `r13` on x86-64, `x8` and `x20` on ARM64). A notification's
  optional object occupies 32 bytes including its metadata.
  The five-argument `swift_dynamicCast` supports exact casts between
  `Any` and `Int`, `UInt`, `Bool`, `Float`, `Double` and `String`. Each
  has copy, move and destruction witnesses. A failed conditional cast
  leaves the destination untouched. Two-argument class checks use
  separate entry points. General protocol casts, bridging between numeric
  types and arbitrary user-defined payloads remain unsupported. Swift
  printing, Foundation and string hashing share a decoder for short
  inline text and long UTF-8 literals. The direct String entry points and
  protocol witnesses use the same SipHash-1-3 byte stream. ICU builds
  compare and hash NFC text, including canonically equivalent file names.
  Minimal builds compare UTF-8 bytes without normalization.
  String-backed imported keys support conversion to AnyHashable, copying
  and equality, including optional values. A URL resource key and a file
  attribute key with the same raw string compare equal. Other raw types,
  generic AnyHashable construction and full Hashable dispatch remain
  unsupported.
  For these six types and `Any`,
  `swift_allocBox` returns the object and projected storage. Shared boxes
  copy their payload through its witness before modification. Releasing
  the last reference destroys the payload, while `swift_deallocBox`
  frees uninitialized storage. URL values use their own copy and destruction
  witnesses in boxes, arrays and inline existential buffers.
  The Foundation bridge converts contiguous Swift arrays of strings, URLs,
  signed native integers or booleans to and from NSArray. Array literals
  can contain a mixture of these values. Conditional conversion releases
  any initialized prefix on failure. The bridge retains an NSError across
  the Swift catch boundary. Arbitrary element types, reflective array
  metadata and general Swift Error conformances remain unsupported.
- **Carbon/HIToolbox and late AppKit slice** (`src/darwin/carbon_compat.cpp`):
  real global-hotkey registration and dispatch, `UCKeyTranslate` with a US
  QWERTY keycode table, `TIS` layout queries, `CGRectDivide`, CommonCrypto
  SHA-1 (one-shot and incremental with a 96-byte context), Foundation-backed `CFPreferences`,
  UUID creation, late AppKit/EventKit/WebKit class registration, named Cocoa
  constants, host libc bindings, and honest failure returns for the code-signing,
  LaunchServices, CoreAudio and XAR-update services that genuinely do not exist
  on this platform. The US input source supplies a keyboard resource as
  `CFData`. The bridge translates its ASCII keys with Shift and Caps Lock,
  including shifted punctuation. Custom layouts, dead keys and Option
  combinations remain unsupported. This closes some static-link gaps of menu-bar apps
  such as Itsycal. `NSArray` now implements real `NSFastEnumeration`
  (`countByEnumeratingWithState:objects:count:`) with a unit test; its
  `NSBundle localizedStringForKey:value:table:` and several `NSAlert` setters
  remain unbridged and are reported on stderr rather than silently ignored.
- **SwiftUI slice** (`src/darwin/swiftui/`): a minimal compiled SwiftUI app now
  runs. Real ABI-shaped nominal/protocol/conformance descriptors (`Mn`, `Mp`,
  `Mc`) and witness tables back the compiler-emitted metadata symbols; a
  mangled-name parser resolves ordinary Swift names to real metadata (compressed
  symbolic-reference manglings fall back to a documented opaque metadata object
  rather than a fabricated type match); `swift_getWitnessTable`,
  `swift_getTypeByMangledNameInContext*`, `___chkstk_darwin`, Swift `print` and
  the OS-version probe are implemented. The compiled app's own `body` getters
  are invoked, their string literals are extracted from the Mach-O image, and
  the resulting `Text`/`Button`/`VStack`/`WindowGroup` tree is materialised as
  real `NSWindow` → `NSView` → `NSTextField`/`NSButton` widgets through the
  existing AppKit-on-Qt6 bridge. `App.main()` runs the real `NSApplication` loop.
  `@State`/`@Binding` storage and Combine-style `sink`/`send` primitives have
  real semantics and unit tests.
- **Shared C/Objective-C ABI shims**: Foundation geometry (`NSEqualRects`,
  `NSInsetRect`, `NSOffsetRect`, `NSUnionRect`, `NSIntersectionRect`,
  `NSDivideRect`, `NSPointInRect`, `NSContainsRect`, `NSStringFromRect`,
  `NSStringFromRange`) and the `NSZeroPoint` / `NSZeroSize` / `NSZeroRect`
  constants; Foundation reflection (`NSStringFromClass`,
  `NSStringFromSelector`, `NSClassFromString`, `NSSelectorFromString`);
  optimized class queries that preserve the identity of a class receiver,
  exported `NSString` constants (appearance names, attribute keys,
  notification names, binding options, locale/file/URL keys, bundle keys);
  libobjc associated objects, retained and copied properties at declared
  object ivar offsets, weak slots shared by Objective-C and Swift
  (copy, move, reassignment, conditional retain and clearing on deallocation),
  `objc_retainBlock` and `_Block_copy` with shared ownership of heap blocks
  and captured `__block` variables. Capture helpers run when a stack block
  escapes and on its final release. Other covered symbols include
  `objc_begin_catch` / `objc_end_catch`; libdispatch semaphores with real
  blocking; QuartzCore transform math and `CACurrentMediaTime`; and host
  libc / Itanium C++ ABI entries (`fseeko`, `ftello`, `strerror`,
  `pthread_*`, `__Unwind_Resume`, `__cxa_*`, `operator new/delete`). Every
  entry has a real implementation or binds to a real host function; none is a
  trap.
- **Installer** handles HTTP(S), .app, .pkg, .zip and .dmg. The runtime
  verifies a UDIF disk image before calling 7z or 7zz to extract it.
  The diagnostic distinguishes a missing tool from an extraction failure
  and reports the extractor's exit code when available.

## Compiled main nibs

`NSApplicationMain` reads `NSMainStoryboardFile` or `NSMainNibFile` from the main bundle. It looks in
`Contents/Resources`, Base, the development region and English localizations.
A programmatic app can omit both keys. The Qt build supports a subset of
Interface Builder's NIBArchive v1 format with a 16 MiB total interface budget.

- The decoder validates the tables, references, frame sizes and tree depth.
  `diagnose` uses the same decoder without creating windows or calling the
  guest. Missing files, unsupported classes and unresolved storyboard
  placeholders produce diagnostics even when all imports resolve.
- For compiled version 1 storyboards, the loader follows the designated
  window controller to a single content view controller and its view nib.
  The menu, window and view each have a separate object table. The guest's
  controllers receive their outlets before `viewDidLoad` and `windowDidLoad`.
  Segues between scenes and arbitrary storyboard graphs remain unsupported.
- A guest `NSWindowController` can open a separate compiled nib by name.
  The runtime checks its File's Owner class and single window, connects
  the existing controller and calls `windowDidLoad` before `showWindow:`.
  These resources are checked on demand. A main interface check cannot
  predict which windows the guest will request later.
- The bridge creates NSWindow templates, plain NSViews, titled NSBox groups
  and horizontal or vertical separators,
  push buttons, editable and read-only text fields, labels, menus and guest
  Objective-C controllers. Tall fields can display several lines. Actions
  and string outlets wired to a cell use its control. Separate cell objects
  and custom cell drawing remain unsupported.
  Outlets can use a setter or an object instance variable. Connections
  precede `awakeFromNib`, the initial windows and the launch notification.
  Buttons and menu commands with no recognized action stay disabled.
  Numeric text fields accept archived integer values. An attached
  NSNumberFormatter shares its settings with the controller outlet.
  Integer formats support zero padding, field width, integer and
  significant digit limits and signed decimal input. Fractional,
  currency and localized format patterns remain unsupported.
  A popup can show archived titles or bind its content to the arranged
  objects of an NSArrayController. Replacing the bound source updates
  the choices. A bound empty list disables the popup. Sorting, filtering
  and observing in-place mutations of the source are unsupported.
  Menu commands with a nil target follow edits to the action selector
  and look up the current application delegate and application.
  A programmatic `NSBox` can paint a custom fill, border and rounded
  corners and follows theme-dependent colors. Custom boxes in compiled
  nibs and separators containing controls are rejected during diagnosis.
- Tabs include inactive pages. Split views use Qt splitters, and scroll views
  can display plain text editors. User edits deliver `textDidChange:` with
  the source view and its identifier. Programmatic replacements do not send
  a second edit. Missing guest fonts are reported on stderr.
- Archived frames, flexible dimensions and simple parent-edge constraints
  supply the initial layout and resizing. The bridge lacks NSKeyedArchiver nib
  directories and arbitrary custom views.
  Missing controller classes fail at launch. An independent top-level object
  can decline initialization. The loader reports the missing object and
  continues only when it has no children, outlets or actions. Programmatic
  window controllers load their content view controller on assignment
  and send the view through the window's own setter. Unmatched outlets
  are reported on stderr. A successful preflight
  cannot guarantee that a guest implements the expected selectors.

### Programmatic layout

For programmatically created views, the runtime solves horizontal and
vertical constraints when a window opens or the guest requests layout.
It handles edges, dimensions, centers, safe area insets, intrinsic sizes,
manual frames and flipped coordinates. Visual Format strings support
superview edges, adjacent views, numeric and named gaps, size predicates
and alignment. When multiple rows specify minimum margins, the solver
first fits the largest shortfall at the highest priority. Shorter rows
can keep their natural widths. Work on conflicting inputs is bounded.
Single-line baseline alignment uses each widget's font metrics.
An unconstrained child with a flexible width or height can preserve its
insets as the parent resizes. Explicit rules for that axis take precedence.
Cross-axis constraints, multiline baselines, right-to-left mirroring and automatic
layout on every interaction remain unsupported. Conflicting required
constraints leave the original frames intact and produce a diagnostic.

A programmatic view can query `fittingSize` without changing its frame.
A window with a zero requested dimension can fit its content again after
the first layout. The Qt event loop batches changes to constraint constants
and intrinsic sizes in visible windows. Itsycal's week number column can
appear and disappear while the calendar is open. On ARM64 at 150%,
changing the size from small to large to medium to small produced
285 × 440, 360 × 542, 318 × 497 and 285 × 440 pixel windows.
A window controller can attach a hierarchy of titled child controllers.
Their views receive appearance callbacks on presentation. The Qt bridge
supports checkboxes, popup buttons with tagged menu items, single-choice
and momentary segmented controls with images or text, view opacity
and removing and reattaching views. Window positioning remains a compositor
decision on Wayland. Local Qt menus respect an item's image visibility.
The global menu transports text and shortcuts for individual entries.

`NSGridView` can lay out rows of views, measure its content, adjust
spacing and move columns without losing cell identity. Checkboxes can
place a caption above or below the indicator. The grid approximates
baseline alignment with the upper or lower edge. Merged cells, row
hiding and per-cell constraints remain unsupported. Itsycal kept both
weekend checkboxes checked after changing the first day of the week to
Monday, quitting and reopening the app.
Its weekday shading uses `NSColor.secondarySystemFillColor`, which follows
the FinnOS theme's translucent hairline color. A live theme switch updates
the fill without changing the selection.

A delegate can supply an `NSToolbar` with selectable or momentary items,
identifiers, tags, labels and images. The bridge forwards enabled actions
to their targets and reports the items visible after layout. Programmatic
selection updates the strip without firing an action. Qt uses one toolbar
style. Customization, custom item views and autosaving are unavailable.

`NSPopover` supports a content view controller and a panel anchored inside
the host window. The date field accepts local year, month and day edits,
uses the selected locale and preserves the time of day. Return invokes
the default button. Escape and clicking outside dismiss a transient panel.
Panels larger than the host, detached popovers, animation, clock controls
and date ranges remain unsupported. A panel that cannot fit is reported.

### Custom views

The Qt bridge calls a programmatic view's `drawRect:` with a painter scoped
to that view. `NSColor` sets the stroke or fill for rectangles, ellipses,
rounded rectangles and paths built from lines and tangent arcs.
`NSBezierPath` records the current point, bounds and stroke width.
`CGPath` exposes bounds only. There is no general Quartz drawing context
for the view.

Left mouse presses and releases deliver `NSEvent` objects with the window
location, modifier flags and single or double click count. Point and
rectangle conversion handles nested views with opposite Y directions.
Tracking areas, drag selection and event monitors remain incomplete.

Strings can measure a single line and draw it at a point using the current
Qt painter. System fonts expose point size, cap height and descent.
An image copy keeps its own template flag and accessibility description
without acquiring the original's registered name.

### Named images

`NSImage imageNamed:` searches the installed bundle's actual resources
directory, even when the app sees a virtual path under `/Applications`.
The asset catalog reader uses the BOM key tables to match a named facet
to an atlas rectangle. It supports single-block grayscale and alpha
Deepmap2 images compressed with raw or v2 LZFSE blocks. Buttons use
the image's point size, template tint and alternate state. Named sRGB
colors use four components and the catalog's own appearance IDs. Apps
can request light and dark variants, falling back to the system color
when a variant is absent. Window chrome, labels and template images
refresh on a FinnOS theme change. Color image atlases, vector assets
and other compression methods remain outside this reader. Failed image
lookups return nil and log the image name.

### Status images

The Qt backend runs an `NSImage` drawing handler immediately, once, on
a transparent bitmap at 2×. Both orientations, nested image draws,
attributed text with one font, path fills, graphics-state save/restore
and the Porter–Duff operations through XOR are supported. The maximum
drawing size is 1024 × 1024 points. A missing handler, failed drawing
or headless backend returns nil. A name registered with `setName:`
finds the image while the app still owns it.

An image-only status item remains clickable. The existing path field
accepts a file path or an inline bitmap up to 192 × 48 pixels. The shell
checks the decoded dimensions and exact pixel count before display.
Template masks take the shell's current text color, including when an app
uses another appearance. An unreadable image falls back to the grid icon.

### Applications exercised on ARM64

These tests used arm64 Mach-O bundles compiled on macOS from the linked
Objective-C and Swift sources and interfaces with Xcode or Clang and `ibtool`. The resulting bundles
ran with `finn-darwin` on the ARM64 Linux dev VM with Qt 6 and Wayland.
The tests used pointer and keyboard input. The Itsycal test used the published
app directly. No guest binaries are in the tree.

| App | Observed result | Known limit |
| --- | --- | --- |
| [Itsycal 0.29.0](https://itsycal.s3.amazonaws.com/Itsycal-0.29.0.zip) | Installed the original ZIP and opened the calendar from its own day-number icon. Advanced from December 2026 to January 2027, selected February 29 in 2028 and returned with Today. Go to Date accepted February 29, 2028 with Return and March 29 with the arrow button. Escape and an outside click left the date unchanged. | EventKit accounts and events remain unavailable. |
| [DeskTimer](https://github.com/Denyam/DeskTimer/tree/654a10ee96b0f6e005781f3df0a7e317bb9f13f4) | The Release bundle counted down, stopped at 10 seconds, resumed and displayed “Time elapsed!” at zero. The alert closed with OK and with Return in separate runs. | The app reads `/System/Library/Sounds`. That directory was absent, so the alarm was visual only. Its original interface connects no action to Restart. |
| [Rechner](https://github.com/Clashsoft/Rechner-macOS/tree/24db11ec7ebfebf9fd5378bef23c8ab9bcf5f889) | The installed Xcode Release app calculated 7 × 6 = 42, 1 ÷ 4 = 0.25 and the sum of 2 through 4 = 9. Two presses of C reset both operands. The console also accepted a typed calculation. | The guest's console log uses the previously selected operator for typed commands. |
| [Base64 1.1](https://github.com/jaseemtan/base64/tree/a9cd2e69ed40fef58afcbe68643a3f22a99f3a48) | Installed the Xcode Release bundle, typed `Hello FinnOS`, copied `SGVsbG8gRmlubk9T` from the output, switched tabs and pasted it. Decode returned the original text. About opened twice and showed the bundle version and website. | The requested Monaco font was absent on the test VM. The editor used its default font. |
| [Count Characters](https://github.com/jpavley/Count-Characters/tree/00f3fcaa0a99e301dcc3207ec6108a6d704791fc) | Installed the bundle, launched the installed copy, counted `FinnOS` as 6 and `İstanbul` as 8, and handled empty input. Quit worked from the menu and Ctrl+Q. | The XIB contains an unused `countButton` outlet absent from the delegate. The button's `countIt:` action is connected. |
| [LetterCountChallenge](https://github.com/preble/Cocoa4eSolutions/tree/676242ad283d6466b5bbfac2c24578625d9e704a) | `awakeFromNib` cleared the output. Entering `Hello FinnOS` and clicking the button gave 12. | The unused `textField` outlet is absent. The input and output properties are connected. |
| [Random](https://github.com/preble/Cocoa4eSolutions/tree/676242ad283d6466b5bbfac2c24578625d9e704a) | The controller's direct outlet displayed a date, then `Generator seeded`, then an integer matching the guest's log. | The date uses UTC. |

The session launches installed bundles with the AppKit window size in
points. Qt scales the Wayland buffer. For example, DeskTimer's 480 × 400
window uses 720 × 600 pixels at 150% on the ARM64 VM. Relaunch after
switching to or from a scale below 100% to apply the smaller multiplier.

### Intel Linux and universal bundles

The x86-64 check used an emulated Linux machine with Qt 6, Xvfb and
Openbox. A test client sent the same status and popup action records as
the FinnOS shell. Pointer and keyboard events went to the Qt windows.

- The original [Itsycal 0.15.15 ZIP](https://d1w6hgnrqxn8i.cloudfront.net/Itsycal-0.15.15.zip)
  contains Intel and ARM64 slices. The installed Intel copy resolved 449
  imports, opened its calendar, crossed the December–January boundary,
  selected December 28 and jumped to February 29, 2028 through Go to Date.
  The ARM64 copy also opened, advanced the month and changed themes
  in place. The independent updater declined initialization. Calendar
  accounts, event sync and app updates remain unavailable.
- Intel Release builds of the linked Rechner and Base64 sources returned
  42 for 7 × 6 and round-tripped `Hello FinnOS` through `SGVsbG8gRmlubk9T`.
- The Intel DeskTimer bundle stopped at 11 seconds, resumed and displayed
  its alarm. A separate compiled AppKit app received 1001 after selecting
  its second sheet button on both Linux machines. Its ARM64 build also
  returned 1000 for the first button and ignored a disabled third button.
- A compiled Swift probe exercised strings, numbers, dates, UUIDs,
  notifications, arrays and URLs on both Linux machines. The two runs
  matched the native results apart from the generated UUIDs.

The tested 0.29.0 executable is ARM64 only. `finn-darwin` runs a matching
CPU slice. The archive SHA-256 values used for these checks are
`35116fb8a6afe79ca6177554774be9a4c961f1bf47371c7a8f0f39a8b0c7d331`
for 0.15.15 and
`612f2300340a48b6ea959982a754b5596aa78138485717b1a94bec6df7b9d8b0`
for 0.29.0.

## Global menu bar (screen-top)

As on macOS, a guest app's **main menu is not in its window**: `finn-darwin`
publishes the `NSMenu` tree to a per-pid state file
(`/run/finn/state/macos-menu-<pid>.tsv`, format in
`src/common/macos_menu_bar.hpp`) and `finn-shell` renders it in the
screen-top bar (`MacOSMenuBar.qml`) while a `finn-darwin` window is
focused — bold app menu first, then File/Edit/…, clock at right. Picking
an item writes `macos-menu-action-<pid>`; `finn-darwin` polls it on the Qt
event loop (one stat per 100 ms tick), dispatches the item through the
same target/delegate/action path as a `QMenuBar` action, and removes the
file. Publishing is coalesced (an unchanged tree is never rewritten) and
triggered from `setMainMenu:`, `addItem:`, and the menu/item title,
enabled and submenu setters. The guest removes the file on window deactivation
and exit. The shell ignores main menus, popups and status items from exited
processes, including files left behind by an abrupt exit. `FINN_DARWIN_WINDOW_MENU=1`
restores the legacy per-window `QMenuBar` in the guest chrome;
`FINN_MACOS_MENU_BAR=0` disables publishing. `NSMenu` population is
incremental now (`addItem:` appends one `QAction` instead of rebuilding
the whole menu, which was O(n²) at startup).

When a press transfers focus to the shell, the shell keeps the original
window's menu through the press and while its dropdown is open. Dismissing
the menu returns focus to that window if it is still available and no other
app has taken focus. The nib bridge maps supported single-key Command
shortcuts to Control.

For `NSStatusItem` popup menus, `finn-darwin` registers status items as apps create them
(`workspace_shims`), publishes their menus to
`macos-status-<pid>.tsv` (button title included, via `-title` or
`-attributedTitle`), and `finn-shell` renders them at the right of the
top bar regardless of focus; picks dispatch by (status index, path).
The legacy always-on-top status strip is suppressed in global mode.
Manual `popUpMenuPositioningItem:atLocation:inView:` /
`popUpContextMenu:withEvent:forView:` popups publish to
`macos-popup-<pid>.tsv`. The call returns immediately. The runtime keeps
the menu alive until a pick, replacement or exit. Indexed insertions keep
the order of commands and separators. When a command has no target,
dispatch checks the source window's responders before the app delegate.
An outside click dismisses the current presentation. Showing the same
menu again starts a new sequence.

For a view in a Qt window, the version 2 popup header carries the origin
relative to the top left of that window and its logical dimensions.
The shell maps that point through the active window frame, including
fractional scale, and keeps the menu inside the screen. Version 1 screen
positions remain readable. Submenus open on click up to three levels deep.

Verified end-to-end with a compiled test app (app/File menus, separator,
disabled item, nested Export submenu, status item with attributed
button title, Quit) on the aarch64 dev VM and on a macOS host: publish,
per-item dispatch including the nested submenu and the status-item
Quit, disabled-item refusal, status Quit exit 0, and file removal on
exit. Screenshots of the shell bar and open dropdown are in the change
record; `tests/unit/test_macos_menu_bar.cpp` covers the wire format and
`test_darwin` covers publish/coalesce/dispatch for both surfaces
in-process.

## How missing capabilities fail

`src/darwin/framework_coverage.cpp` is a single data-driven registry of
unimplemented frameworks and ABI symbols. `status`, `diagnose` and the
loader's launch-failure message all read it, so the answer cannot drift between
commands:

- `finn-darwin status` prints the full, explicit not-implemented list.
- `finn-darwin diagnose <binary | App.app>` prints the linked dylibs, every
  imported and missing symbol, the subset of missing symbols with a known
  explanation, the linked-but-unimplemented frameworks with reasons, and a
  verdict. It exits `0` when runnable, `2` when the binary needs something we
  cannot provide, and `1` on a malformed target. The pre-flight walks the
  bundled `@rpath` dylib closure (so imports satisfied by real bundled
  frameworks such as Sparkle are not reported as missing) and ignores weak
  imports, matching what `load_and_run` actually binds. It prints the entire
  missing list, not a truncated sample.
- `finn-darwin run <binary>` refuses to start when any strong import is
  unresolved. It exits non-zero with a message of the form
  `cannot launch: unresolved macOS symbols (N): ... [reason]`, naming every
  symbol and explaining the ones we know. `--allow-missing` is the explicit
  opt-in that binds those imports to a trap; it is never the default.

A Swift hello-world binary is covered by the host test below. Larger
binaries can still require unsupported runtime and standard library symbols.
For apps importing `NSApplicationMain`, the [main nib check](#compiled-main-nibs)
runs after the strong imports resolve.
Installation reports the launch check separately for each copied bundle.
A passed check covers the CPU slice, imports and supported main interface.
Guest code may still need a missing selector or drawing operation at runtime.

## What is genuinely not implemented

| Framework / capability | Why it is not provided here |
|---|---|
| SwiftUI (full framework) | Only the minimal slice above exists. The modifier DSL, most property wrappers, navigation, lists, animations and the full SwiftUI render graph are not implemented. Apps beyond a Text/Button/VStack/WindowGroup hello-world still report their missing symbols honestly. |
| Full Swift standard library and runtime | Core heap/ARC/once ABI plus mangled-name lookup, witness-table resolution and a few stdlib entry points are implemented. Compressed symbolic-reference manglings are not fully demangled, and generics, error existentials, concurrency and stdlib collections remain absent. Some ordinary compiled Swift binaries are still blocked. |
| Metal / MetalKit | No device, command queue, pipeline state, shader compiler or `MTKView`. |
| WebKit | No web renderer or `WKWebView`. |
| CoreData | No managed object model, context or persistent store coordinator. |
| Combine, Security/Keychain, CloudKit, StoreKit, AVFoundation, MapKit, HealthKit | No implementation; linked frameworks and imported symbols are reported by name. |

Other deliberate limits of the implemented subset:

- The bridge stores text as UTF-8. A substring that splits a UTF-16
  surrogate pair uses U+FFFD for the isolated half. A whole pair stays
  intact and counts as two units in `NSString.length` and `CFStringGetLength`.
- Date formatting supports the system time zone and the Gregorian calendar.
  Per-formatter time zones and custom calendar objects remain unsupported.
  Without ICU, date templates and locale overrides are unavailable.
- Custom operation queues for notification delivery are unavailable.
  Registration reports this and returns nil.
- `NSDateFormatter` does not implement style-based presets (`dateStyle`,
  `timeStyle`); the explicit `dateFormat` path is the supported one.

## Observed ceiling with real packages

Installation and execution are separate capabilities. The installers handle
real App Store / vendor packages correctly (`.zip` for Itsycal and Hidden Bar,
`.dmg` for Nightfall, `.pkg` for AquaSKK), but launching the installed binary
still fails honestly when it needs frameworks we do not implement:

Counts below are from `finn-darwin diagnose` on the aarch64 dev VM after the
shared ABI shim slice. They include imports from bundled dylibs (Sparkle,
MASShortcut) that the loader really maps; the smaller `run` refusal lists only
the symbols that are still unresolved at bind time.

| Package | Install | Launch diagnosis |
|---|---|---|
| Itsycal | succeeds (real `.zip`) | 224 unresolved across 5 frameworks; 26 at load time (down from 38): Carbon/HIToolbox hotkeys and TIS/UCKeyTranslate (`_RegisterEventHotKey`, `_UCKeyTranslate`, `_TISGetInputSourceProperty`, ...), ten AppKit classes and `__availability_version_check` |
| Hidden Bar | succeeds (real `.zip`) | 577 unresolved across 18 frameworks; 98 at load time (down from 119), including WebKit (`WKWebView`, `WKUserContentController`), Security, ServiceManagement and 40+ AppKit classes |
| AquaSKK | succeeds (real gzip+cpio Payload from an Apple TOC) | 80 unresolved across 4 frameworks at diagnosis, down from the original 134; the remaining ones are libc++ `std::__1::basic_string`, locale and exception typeinfo symbols |
| Nightfall (3.1.0) | succeeds (looping `Applications` symlink tolerated) | 671 unresolved across 15 frameworks; 513 SwiftUI/Combine mangled metadata and dispatch thunks |
| Rectangle (2.0.4) | succeeds (real `.dmg`) | 1128 unresolved across 19 frameworks; links SwiftUI and Combine; 98 at load time (down from 119) including WebKit (`WKWebView`, `WKContentRuleListStore`), Security/CodeSigning transforms, ServiceManagement, IOKit power assertions and 40+ AppKit classes |
| Figma Agent | succeeds (real `.dmg`) | architecture mismatch: x86_64-only binary on an aarch64 host; 190 unresolved as well |

This is the ceiling, not a bug to paper over: a `.app` can be unpacked,
registered and given an icon while `finn-darwin diagnose` still refuses to run
it. Neither path claims the app is runnable when it is not. The SwiftUI wall is
now partial rather than total: a minimal `Text`/`Button`/`VStack`/`WindowGroup`
app imports a few dozen compiler-generated metadata symbols, and those are
backed by real descriptors and thunks in `src/darwin/swiftui/`. Larger SwiftUI
apps still import hundreds of additional `_$s7SwiftUI...`/`_$s7Combine...`
descriptors, modifiers and dispatch thunks that are not registered, and
`diagnose` keeps naming every one of them instead of inventing metadata. The
full render graph remains Apple-private and is not claimed.

## Real downloaded apps: current status

The table below records `finn-darwin diagnose` on the aarch64 dev VM for the
real packages in `/tmp/finnapps/`, after installing each into
`~/.local/share/finn/macos/Applications`. The diagnose count includes imports of
bundled dylibs (Sparkle, MASShortcut) that the loader really maps; the smaller
`run` refusal list is the set that actually blocks launch.

| App | Install | Diagnose (baseline) | Load-time refusal (baseline) | Current |
|---|---|---|---|---|
| Itsycal 0.29.0 | succeeds (real `.zip`) | 224 → **0** | 26 → **0** | launches and stays alive; its compiled binary and bundled dylibs bind cleanly. Rendering is only partial: the live window is an empty `NSAlert` because `NSBundle localizedStringForKey:value:table:` and several `NSAlert` setters are not bridged; these are named on stderr, not faked. |
| Hidden Bar 1.13.2 | succeeds (real `.zip`) | 569 | 119 | precise wall: the Swift *Foundation overlay* ABI — `URL`, `Data`, `Date`, `UUID`, `Locale`, `CharacterSet`, `JSONDecoder`/`Encoder`, KVO, `Hasher.combine`, weak-reference and enum-tag runtime entry points — plus `SMAppService` (ServiceManagement). None is registered, so `diagnose` names every one. |
| Nightfall 3.1.0 | succeeds (real `.dmg`) | 641 | — | precise wall: 513 SwiftUI/Combine mangled metadata and dispatch thunks beyond the minimal slice; the full render graph is not implemented. |
| Rectangle 2.0.4 | succeeds (real `.dmg`) | 1101 | — | precise wall: SwiftUI/Combine metadata, WebKit (`WKWebView`, `WKContentRuleListStore`), Security/CodeSigning, ServiceManagement, IOKit power assertions and 40+ late AppKit classes. |
| AquaSKK 4.7.3 | succeeds (real `.pkg`) | 80 | — | not yet addressed; libc++ string/locale/exception typeinfo |
| Figma Agent | succeeds (real `.dmg`) | 190 | — | **architecture mismatch**: x86_64-only binary on an aarch64 host; no amount of symbol coverage can run it here, and this runtime does not claim to emulate x86_64 |

Retest on 2026-12-07 (aarch64 dev VM, `finn-darwin` built from this tree,
isolated `HOME`): Itsycal (current release, real `.zip`) installs and
`diagnose` exits 0 — 479 imported symbols, 0 missing, ~90 ms — and the app
**stays alive** under `run` offscreen. Deeper probing the same day
(host + VM) found the real startup sequence: a modal "Move Itsycal to
the Applications folder" alert (now satisfied by reporting the canonical
`/Applications/<App>.app` bundle path for bundles installed under an
`Applications` directory), CocoaBindings `bind:` calls (now backed by a
real KVC/KVO slice in Foundation), and several bridge crashes on the way
(`_NSDictionaryOfVariableBindings` argument order, a 40-byte
`NSTrackingArea` allocation, guest-subclass instance sizes smaller than
bridge superclass layouts, and foreign-pointer releases — all fixed;
release validation now checks the live-allocation set). Under
AddressSanitizer it then runs 20 s clean and **does** call
`systemStatusBar`/`statusItemWithLength:`; Release builds originally
segfaulted in the guest animation-block/bind path (a bogus `self`
reaching `objc_msgSend` from a guest block — plus a `_Block_copy` that
never ran copy helpers and a wrong `BYREF` flag constant, both fixed,
with `objc_msgSend` now validating receiver/selector before any
dereference). It survives full runs in both builds now. The
guest-layout mismatch behind the old `EventCenter` stalls is fixed:
guest ivar offsets are baked assuming an 8-byte superclass, while
bridge superclasses are larger C++ structs, so subclass ivars
collided with bridge fields (a view controller's `view` slot held its
`EventCenter`). Class realization now patches ivar offset slots by
the per-level delta (`realized superclass size − ro.instanceStart`)
and sizes allocations for bridge superclass + own ivar span; the
intermittent startup SIGBUS is also fixed (the mapped-pointer probe
now uses a kernel-mediated one-byte read instead of `msync`, which
reported success for past-EOF file pages). Itsycal now sets its
status-item button image and **publishes a status file**
with its [button image](#status-images). A button click
dispatches the guest's `statusItemClicked:` action, opening its
popover window. `NSAnimationContext` passes the group context to
the changes block and restores the previous context before completion.
An animator applies the requested final value synchronously. There is
no interpolation. `NSArray` supports finding an index by value or by a
predicate with early termination. The clock and menu use manual
`popUpMenuPositioningItem:` popups and a calendar update path whose
EventKit predicate/fetch surface is implemented against the
honestly-empty store (access is denied by default;
`FINN_DARWIN_EK_GRANT=1` simulates a grant for diagnosis). Maccy 2.8.0
(real `.zip`) installs; `diagnose` exits 2 with 1,309 missing symbols
across 26 frameworks (SwiftUI/Combine wall; down from 1,742 after the
TIS/AX/Swift-runtime batches below). Rectangle 2.0.5 (real `.dmg`) cannot
be extracted on the VM without `7z` — the installer reports that
honestly — so the `.app` was extracted on a Mac and installed directly:
`diagnose` exits 2 with 467 missing symbols (down from 2.0.4's 1,101 in
the table above; SwiftUI/Combine metadata remains the wall).

The 2026-12-07 runtime batch behind those counts: `_swift_deletedMethodError`
(libswift trap semantics), `___sincos_stret`, `_proc_pidinfo` (honest
`ENOSYS`), `_objc_exception_throw` (uncaught-exception terminate),
cross-platform `libbz2` binding, TIS copy/list/property functions with
the standard US-layout values and `kTISProperty*` constants, and the AX
family returning `kAXErrorFailure` with nulled out-params (there is no
accessibility daemon; `AXIsProcessTrusted` is honestly false). Still
missing by cluster (Maccy): SwiftUI descriptors ~595, Swift stdlib
manglings ~918, Swift C-runtime ~65 (array/generic-metadata/dynamic-cast
ABI surfaces where a wrong guess corrupts guest state, so they stay
reported rather than faked), Carbon TIS remainder, Vision/AppIntents
classes.

The 2026-12-07 follow-up batches behind the 1,309/467 counts: Swift
`print` now decodes the variadic `Any` existential buffer with its real
call-site layout (`_ContiguousArrayStorage` count at +16, 32-byte
elements, metadata at +24) including small/static/heap `String`
representations, so compiled hello-world programs print and exit 0;
`_swift_getTypeByMangledNameInContext2` and
`...InMetadataState2` aliases (layout verified at Maccy call sites);
`Int`/`UInt`/`Bool`/`Double`/`Float` nominal metadata; the
`__swiftEmpty{ArrayStorage,DictionarySingleton,SetSingleton}` immortal
empty-collection singletons; `__swift_stdlib_operatingSystemVersion`
(14.0.0, matching the `NSProcessInfo` string);
`__swift_stdlib_reportUnimplementedInitializer` trap semantics;
`+instancesRespondToSelector:` on `NSObject`; libdispatch
`dispatch_walltime`, QoS queue attributes, groups (real
enter/leave/wait/notify), and timers. Group notifications run on the
thread that empties the group or registers an immediate notification.
A timer waits for resume and a deadline, accepts a new deadline while
running and delivers callbacks on its worker thread. A callback can
cancel the timer and drop the last handle. Groups and timers retain
captured values through delivery and release them on completion,
replacement or cancellation. Target queues and timer leeway are
ignored. The runtime reports other source types and leaves them idle.
Foundation gained multi-range
`NSIndexSet`/`NSMutableIndexSet`, a real `NSSet`/`NSMutableSet`,
`-[NSDictionary addEntriesFromDictionary:]` and dictionary fast
enumeration, `-[NSMutableArray sortUsingComparator:]`,
`-[NSUserDefaults arrayForKey:]`/`dictionaryForKey:` and
`NSObject +instancesRespondToSelector:`; AppKit gained unscheduled
`NSTimer` inits actually started by `-[NSRunLoop addTimer:forMode:]`,
`NSScreen` geometry from the host display (zero frame headless),
paragraph-style storage, `NSView` layout marks and containing-window
`close`, scroll-view `drawsBackground`, `NSBezierPath` fill/stroke entry
points (recorded paths at that stage, now painted by Qt), and status-item
`setAutosaveName:`. Guest superclass resolution also now follows
two-hop superref→classref slot chains to the real superclass. Verified
on the host and in an isolated VM copy: clean builds, `test_darwin`
(including new live index-set/set/dictionary/sort/timer/dispatch
checks), Itsycal alive through repeated 12–20 s runs, MenuTest popup +
status-Quit end to end, both Swift probes
printing correctly, and `diagnose` at 1,309 (Maccy) / 467 (Rectangle)
missing symbols in ~15 ms each.

The next 2026-12-07 batch fixed the guest-layout mismatch itself.
Guest ivar offsets are baked assuming an 8-byte superclass, while
bridge superclasses are larger C++ structs whose fields sit at those
low offsets, so subclass ivars overwrote bridge fields (a view
controller's `view` slot held its `EventCenter`). Class realization
now performs the non-fragile-ABI adjustment libobjc does: each
class's ivar offset slots are shifted by
`realized superclass size − ro.instanceStart` (once per ivar list),
and allocations are sized for bridge superclass + own ivar span.
With that, Itsycal's constraint setup, `EventCenter` fetches, and
popover window path ran through. The remaining `setDuration:` warning
was later traced to a missing context argument in the bridge's block call.
The intermittent startup SIGBUS is fixed too: the mapped-pointer
probe now uses a kernel-mediated one-byte read (`vm_read_overwrite` /
`process_vm_readv`) instead of `msync`, which reported success for
past-EOF file pages whose reads fault. Status items are now
first-class for icon-only apps: the status wire line carries a
has-image flag and a path or [inline bitmap](#status-images).
Button clicks dispatch a `b` action that fires the
guest button's target/action, and the action poller now consumes
actions before publishing (publishing an empty main menu previously
deleted pending actions for menu-bar-only apps). Foundation gained
`-[NSString stringByAppendingFormat:]` (printf subset incl. `%@`),
`+[NSArray arrayWithArray:]`, `+[NSSet setWithArray:]`,
`-[NSArray sortedArrayUsingComparator:]`, and
`+[NSObject instancesRespondToSelector:]` was already covered above;
AppKit gained `NSTimer` run-loop scheduling (previous batch),
`-[NSWindow frame/screen/occlusionState/setFrameTopLeftPoint:/convertRectFromScreen:/convertRectToScreen:/invalidateShadow/makeFirstResponder:/firstResponder]`,
`-[NSApplication unhideWithoutActivation]`, `NSBezierPath`
rect/oval/empty constructors and `-CGPath`, a real `CGPath`
rect storage with `CGPathCreateWithRect/GetBoundingBox/Release`, and
`CAShapeLayer` path/fill/stroke/line-width storage. Empty-collection
singletons (`___NSArray0__`, `___NSDictionary0__`) are now immortal
(their refcount is pinned) so guest ARC releases cannot deallocate
the shared objects. EventKit gained `reset` and
`calendarsForEntityType:` against the honestly-empty store
(`FINN_DARWIN_EK_GRANT=1` simulates a grant for diagnosis; denied by
default). Verified on host and in an isolated VM copy through clean
builds (the Linux `process_vm_readv` probe initially needed
`_GNU_SOURCE`/`errno` fixes found by the VM compiler), ASan-clean
20 s-class Itsycal runs publishing its status file and answering
button clicks, MenuTest end to end, and unchanged Maccy/Rectangle
diagnose counts (1,317 / 477).

The next batch implemented the static-variable (`vgZ`) cluster, with
the return convention verified at compiled call sites: Swift writes
these results through the caller-set indirect-result buffer in x8 (the
following getter then reads self from that buffer via x20), so every
entry is an sret-capturing naked trampoline like the Date inits.
Covered: `Date.distantFuture`/`distantPast`/`now` (values verified
against host Foundation), `Locale.current`/`autoupdatingCurrent`
(identifier derived from `LC_ALL`/`LC_MESSAGES`/`LANG` with suffixes
stripped, `en_US` fallback) plus the `Locale.identifier` getter,
`JSONEncoder.OutputFormatting.sortedKeys`/`prettyPrinted` and their
`rawValue`, `String.Encoding.utf8` and its `rawValue`, the three
`CharacterSet` statics (converted from by-value returns, which the
call sites show were wrong), `NSNumber` integer/boolean literals and
the `Bool`→`NSNumber` bridge (via the real ObjC factory methods), and
`NSSound.beep()` (terminal bell, same recorded behaviour as `_NSBeep`).
Two latent bugs surfaced and were fixed: `CharacterSet.contains`
takes its scalar in x0 and self via the x20 buffer (host checks moved
to a `cs_contains_value` helper), and `is_live_backing` now
range-checks candidates before dereferencing the heap header. A
compiled probe exercising the whole cluster prints the host-verified
values on host and VM and is clean under ASan. Maccy: 1,317 → 1,309;
Rectangle: 477 → 467.

The following batch converted the `URL` shims to the real buffer ABI
(the open risk noted in the previous batch). Verified at host-compiled
call sites: `URL` is indirect — methods receive self's projected
buffer in x20, URL results arrive through the x8 sret buffer, `==`
takes projected-buffer pointers, and `Optional<URL>` keeps the
16-byte stride with nil encoded as two zero words (host
`MemoryLayout`/`withUnsafeBytes` dump). Getters capture x20 in naked
tail-branch trampolines (reading x20 inside a plain C++ body proved
unreliable: some builds' prologues reuse the register, which silently
failed getter self-resolution in the unit-test binary). `URL` also
owns an NSURL that can be passed to Objective-C. Copying retains
it, moving transfers ownership, and destroying the last copy releases it.
The bridge supports out-of-line URL operations. Calling private URL
protocol methods directly is unsupported. Imported static type metadata
uses the candidate in the loaded image. Cross-image type uniquing and
dynamic foreign metadata initialization remain unsupported. Two helper
bugs were fixed on the way: empty-authority URLs (`file:///`) lost
their `//` on reassembly, and `path` now strips a trailing slash
except for `/`. `appendingPathComponent(_:isDirectory:)` and the
`.standardized` property landed with it. Compiled probes match host
Foundation byte-for-byte on host, in the ASan test binary, and under
ASan CLI; the `test_darwin` live probe now covers the URL cluster.
Rectangle: 468 → 467 (the `isDirectory` symbol); Maccy unchanged at
1,309 (its URL symbols were already registered).

The next batch implemented the verified `vg` getter cluster:
`String.count` (grapheme count over the real small/heap/static string
encodings — the non-ASCII small-string kind 0xA is now recognized by
all decoders), `String.capitalized`, `String.removingPercentEncoding`
(nil on malformed input, direct-register optional encoding),
`Array.count`, and `String.hashValue` (self-consistent through the
runtime's SipHash hasher). `Foundation.Notification` is implemented
end to end: the `NSNotification`→`Notification` bridge writes the
real 64-byte layout (name, `Any` existential with null-metadata=nil
encoding, userInfo storage pointer), the type carries a real
copy/destroy value-witness table sized to match, getters resolve
self from the projected value buffer / heap box / direct pointer by
scoring plausible bodies, and `String`↔`NSString` bridges landed
with it. Compiled probes verify the round trip (post → observe →
`name.rawValue` and nil-object checks) on host and under ASan;
`__DataStorage` and `URLComponents` getters remain open because our
`Data` representation is not the real storage-object layout and
`URLComponents` has no constructors yet. Maccy: 1,328 → 1,317;
Rectangle: 484 → 477.

The next 2026-12-07 batch worked the diagnose lists down by cluster:
103 nominal descriptors (`...VMn`) and 81 metadata accessors
(`...VMa`, as per-type trampolines returning real metadata boxes)
from the Maccy/Rectangle lists, plus 166 conformance records
(`...Mc`, verified at call sites to be loaded as data and passed to
`_swift_getWitnessTable`). Two latent runtime bugs surfaced while
verifying with compiled Swift probes: the overlay's metadata blocks
had no value-witness pointer at meta−8 (compiler-emitted
`allocate_value_buffer` dereferences it unconditionally), and its
`...VMa` symbols were registered as data objects instead of the
accessor functions guests call — both fixed, along with the opaque
value-witness table layout (buffer-witness fields, size at +0x40,
flags at +0x50). Date getters/`UUID.uuidString` are implemented with
their verified ABIs (sret writes captured before any prologue can
clobber x8 — naked trampolines on arm64 — and getter self read from
the projected value buffer when it lives in a guest image, falling
back to the direct register otherwise); compiled probes print
`1234.5`, the exact reference-date interval, and stable v4 UUIDs.
Maccy diagnose: 1,653 → 1,328; Rectangle: 541 → 484.

## Verification

On macOS with Xcode the unit suite compiles Swift binaries for the CPU
of the test process. It runs a hello-world guest, then checks the output
of a Foundation probe that prints dates, a UUID, a notification name,
Boolean and floating-point values, encoding flags, URL components and
conditional casts including a long non-ASCII string. It also exercises
empty and nonempty Swift arrays, NSArray literals, a rejected cast,
typed file keys, directory enumeration and its missing-directory error.
This test skips when the host cannot compile the probes. The Foundation
probe also ran as a Mach-O executable under the Linux Qt builds for
ARM64 and x86-64.

```sh
make -C tests/unit test_darwin && ./tests/unit/test_darwin
make test-unit
make -C src/darwin finn-darwin
finn-darwin status
finn-darwin diagnose /path/to/App.app
```
