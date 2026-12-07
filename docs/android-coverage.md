# Android 17 runtime coverage (`finn-android`)

`finn-android` is FinnOS's clean-room Android application runtime. It is a
compatibility layer, not a virtual machine and not a container: there is no
Android system image, no kernel, no Zygote, no Binder and no emulator. App
bytecode executes directly on the host CPU in the FinnOS DEX VM
(`src/android/dex_vm.*`), framework calls land in a native C++ layer
(`src/android/framework*.cpp`), host-ABI native libraries from the APK are
`dlopen`ed and called through JNI (`src/android/jni_bridge.cpp`), and the
microG surface is served in-process (`src/android/microg_provider.cpp`).
The whole layer is a few hundred KiB of shared code — the microG provider
packages themselves are zero-payload system-package registrations, not APK
files — so it installs inside the FinnOS image (`make install` →
`/usr/local/bin/finn-android`) without the multi-gigabyte footprint of a
system image.

Target: **Android 17 (API 37)**. That is the platform version the runtime
checks `minSdkVersion` against and seeds `Build.VERSION.SDK_INT` with; it is
not a claim that the Android framework is reimplemented.

## Installing apps

- **CLI**: `finn-android install <local.apk>` (also `.xapk`/`.apkm`/`.apks`
  bundles, split APKs, and `.obb` payloads). Remote URLs are refused —
  download the file first, then install it.
- **Files**: `.apk` is associated with `finn-android.desktop`, so opening an
  APK from Files installs it.
- **Store**: Finn Store's Android providers (Aurora Play delivery, F-Droid)
  download the APK/splits and hand off to `finn-android install`.
- Every install runs the signature check below first: an APK whose contents
  were changed after signing is refused. Unsigned APKs install with a
  warning. Permissions from the manifest, the signer certificate
  fingerprint and ABI list are recorded in
  `~/.local/share/finn/android/registry.conf` and surfaced by
  `finn-android diagnose`.
- `finn-android run <package|app.apk> [--headless]` executes the launcher
  activity's lifecycle (`<init>`, `onCreate`, `onStart`, `onResume`) and
  prints exactly what ran, what threw, and what was defaulted.

## What executes

| Area | Implementation | Honest boundary |
|---|---|---|
| ZIP / APK | `zip_reader.*` — bounds-checked central-directory reader, Stored+Deflate via zlib, CRC-32, traversal rejection | ZIP64 not decoded; oversized entries refused |
| Manifest / resources | `android_format.*` — binary AXML (UTF-8/UTF-16 pools, typed attributes, manifest `android:theme` ids), `resources.arsc` entry-key resolution plus style-entry decoding (parent chain + attribute map) used by `TypedArray` | String *values* from arsc are not decoded yet (`Resources.getString` returns "" and logs); qualifier selection takes the first config chunk for an entry. When a style chain leaves the app package into a framework (0x01) parent that cannot be resolved further, platform attributes count as *present* for `TypedArray.hasValue`, and `android:windowActionBar` (0x01010057) reads true — the base Material/Holo platform value; app-side NoActionBar overrides in the app arsc still win. No vector-drawable inflation |
| Signature | `apk_signature.*` — APK Signature Scheme v2: signing-block parse, per-spec SHA-256 content digests (1 MiB chunks, EOCD rewrite), RSA PKCS#1 v1.5/SHA-256 and ECDSA P-256 verification against the signer certificate (own SHA-256/DER/bignum); v1 MANIFEST.MF + CERT.SF digest chain. Install/run refuse APKs whose checked digests mismatch or whose RSA/ECDSA signature fails; every split APK is checked too | PSS and SHA-512 algorithms are reported in diagnostics, not verified (and not treated as tampering); DSA unsupported. v1 PKCS#7 block signatures are not cryptographically verified (digest chain only) |
| DEX runtime fixture | `dex_runtime.*` — header verification (Adler-32, SHA-1), string/type/proto/field/method/class tables, code items with exception tables, full opcode table with widths, payload-aware disassembly | OAT/VDEX not loaded (APKs ship DEX) |
| Bytecode VM | `dex_vm.*` — executes the full Dalvik instruction set (moves, constants, all int/long/float/double arithmetic and conversions with Java saturation semantics, branches, packed/sparse switches incl. payloads, fields, arrays, `filled-new-array`, `fill-array-data`, monitors, try/catch with move-exception, all invoke kinds with virtual/interface/super dispatch, `<clinit>` on first active use) | `invoke-polymorphic`/`invoke-custom` fail loudly. One window: `startActivity` to another activity is logged, not navigated. String length/charAt/substring count Unicode code points, not UTF-16 units (astral characters differ) |
| Framework (`java.*`) | `framework.cpp` — Object/String/StringBuilder/System/Math/wrappers (incl. Integer/Long bit utilities)/Class introspection (`getCanonicalName`, enclosing/declaring class, superclass, primitive/anonymous checks) + reflection-lite (Method.invoke, Field get/set, Constructor.newInstance), Throwable family with VM-frame stack traces, Thread (+`getStackTrace` from real VM frames), collections (ArrayList/HashMap/HashSet/Arrays/Collections incl. empty singletons/Objects/UUID/Iterator, LinkedHashMap/ConcurrentHashMap/CopyOnWrite collections, `List.toArray(Object[])` fills a supplied array), `java.util.concurrent.TimeUnit` (seeded enum constants + saturating conversions), atomics (AtomicReference/Integer/Long/Boolean/ReferenceArray and the `*FieldUpdater`s Kotlin lazy/StateFlow publication depends on), `ServiceLoader` (discovers the coroutines `MainDispatcherFactory` provider present in the APK) | `String.split` takes a literal separator, not a regex; `Collections.unmodifiable*` pass through (mutations not rejected, counted as defaults). Anything else under `java.*` is defaulted and counted (see below) |
| Framework (`android.*`) | `framework_android.cpp` — Bundle, Intent, Context (files/cache dirs are real, per-package data dir; `attach()` installs the base context and `getApplication[Context]()` return the real Application instance), Activity (`setContentView`→AXML bridge, `findViewById` view objects, `finish`), PackageManager (installed-package queries against the FinnOS registry; `Signature.toByteArray` returns the real signer certificate bytes recorded at install), SharedPreferences (persisted to disk per package), Resources/Assets + theme `TypedArray` (`hasValue`/`getBoolean`/`getInt`/`getResourceId`/`getColor` resolved through the activity theme's arsc style chain, incl. the platform-parent presence rule above), Settings provider (per-install `android_id` generated once and persisted), Environment, Handler/Looper/Message (callbacks run synchronously; `Handler.createAsync` modelled), NotificationManager stub service, Toast (printed to the run log), File and io streams (real host files, incl. delegating buffered/print streams), Uri/URL codecs, TextUtils | Hardware-backed system services with no FinnOS host source (sensor/location/telephony/wifi/connectivity/audio/fingerprint/usb) return null and log it; other services return modelled stubs whose methods are counted defaults. Resource *string/array values* are not decoded from `resources.arsc` yet (getters return zeros/empties and count as defaults). Views are models, not pixels: classic AXML layouts inflate into the Qt6 bridge; there is no SurfaceFlinger, so Compose/`SurfaceView`/GL/Vulkan content is not rendered (an honest fallback window says so) |
| Defaulted calls | Framework-namespace calls outside the modelled set return type-shaped zeros/objects and increment a per-class counter printed in every run report ("defaulted framework classes (top): …") | Defaulting is a compatibility shim, not correctness: behaviour can diverge. App-package classes are never defaulted — a missing app method throws `NoSuchMethodError` |
| JNI / native | `jni_bridge.*` — `dlopen` of host-ABI `lib/<abi>/*.so`, `JNI_OnLoad`, `RegisterNatives`, exported `Java_*` symbols (short and long mangling), calls marshaled through runtime-loaded libffi, full `Call*Method` (plain/V/A, virtual+static; non-virtual aliases virtual), field/static accessors, primitive arrays and regions, strings, direct buffers, monitors, pending-exception plumbing, `GetJavaVM/GetEnv` | Host ABI only: an arm64-only `.so` on x86_64 (or vice versa) is reported, not translated. Libraries linked against Bionic/liblog usually fail `dlopen` on glibc hosts and the `dlerror()` text is shown verbatim. Local/global ref distinction and `DefineClass`/reflection bridges are not modelled. Native code runs with the user's privileges, like every other FinnOS app |
| Install/run | `android_installer.*` — inspect/install/uninstall/list/run, split bundles + OBB, icon extraction from real raster resources, per-package data root (`data/<package>/`) | Apps run as the `finn` user with no extra sandbox (same as native apps today) |

## microG (pre-installed)

`finn-android microg ensure` (also automatic on first run/install) registers
two zero-payload system packages — `com.google.android.gms` ("microG
Services") and `com.google.android.gsf` ("Google Services Framework") —
backed by `microg_provider.cpp`. They cannot be uninstalled; installing a
real microG APK for the same package id replaces the provider row.

Modelled surface: `GooglePlayServicesUtil` availability (SUCCESS),
`ConnectionResult`, fused location (`getLastLocation` returns a completed
task with a null fix — there is no host location source; update requests are
logged and never deliver), legacy GCM registration probes (empty id, honest
"not registered"), InstanceID (per-app generated id persisted by the
provider; tokens throw `IOException`), Google auth (no account: `IOException`,
like microG without sign-in), Google Sign-In (signed-out nulls / failed task),
Games sign-in probe (not authenticated), ads (initialize/load are logged
no-ops; nothing is fetched), SafetyNet/Play Integrity attestation (failed
task — attestation is never forged), Firebase App/Messaging/Auth subsets
(token task fails with "no Firebase project configured").

Signature spoofing: `finn-android microg trust <package>` records that an app
is microG-dependent. FinnOS does **not** forge Google's signing certificate:
PackageManager signature queries return the app's real signer instead, and
apps that verify Google's certificate will fail those checks here. This is
deliberate — the alternative is fabricating a signature.

## Performance notes

Bytecode runs on a predecoded instruction stream with register-pair wide
values and a per-method decode cache; there is no emulator or container
boundary to cross. Native game code that ships a host-ABI build runs as
ordinary host code through JNI (the near-native path). The interpreter is
still an interpreter — expect it to be slower than ART's JIT/AOT for
bytecode-heavy hot loops, and faster than any emulation would be. Run
reports include executed-instruction and invocation counts so this is
measurable per app (`finn-android run --headless <app>`).

## Deliberately not implemented

- ART/AOT compilation, Binder, Zygote, system services beyond the modelled
  set, multi-window/multi-activity navigation, SurfaceFlinger rendering.
- Cross-ABI native-code translation, Bionic binary compatibility beyond
  what `dlopen` accepts.
- Google Play (the vending package is not impersonated), Play Integrity
  attestation, real push registration, real accounts/tokens of any kind.
- Runtime permission prompts: manifest permissions are recorded and
  `checkSelfPermission` answers from them; there is no consent UI yet.

`finn-android diagnose <apk>` reports manifest, SDK range, signature scheme
and verified status, signer fingerprint, DEX verification, native libraries,
and a runnable verdict. A field with no value is absent, never guessed.

## Real-world verification (headless runs)

Real APKs downloaded from F-Droid and run with
`finn-android run <package> --headless` on the dev host (arm64 macOS):

- **F-Droid client** (`org.fdroid.fdroid` 2000053, 3 DEX, 24,530 classes):
  `<init>`, `attach`, `onCreate`, `onStart` and `onResume` all execute on the
  DEX VM (exit 0, ~114k instructions). `Application.onCreate` still throws
  inside Kotlin-reflection module loading (`JavaResolverComponents` receives
  a null provider argument); the activity lifecycle completes regardless.
- **VLC** (`org.videolan.vlc` 13070208, 6 DEX, 33,388 classes): application
  `onCreate` and the full activity lifecycle (`<init>` → `attach` →
  `onCreate` → `onStart` → `onResume`) execute (exit 0).
- **Fossify Clock** (`org.fossify.clock` 10): installs and diagnoses; the
  activity `onCreate` still fails inside obfuscated helper code
  (caller-class/superclass walking in `O5/d`, then a null array parameter in
  the same library). Reported honestly by the run log.
- **Minetest** (`net.minetest.minetest` 5.18.1, native game): installs and
  diagnoses clean (v1+v2 verified). Its arm64/x86_64 ELF libraries cannot be
  `dlopen`ed on a macOS host (Mach-O required) and are reported verbatim;
  on a Linux host of the same ABI the JNI bridge can load them. The Java
  shell reaches `onCreate` but a native game loop is out of reach here.
- **Split bundles**: a `.apks` zip (base + split) installs through the split
  path with per-split signature verification (bundle mechanics verified with
  a synthetic two-APK bundle; a real config-split set behaves the same way).

Host architecture: `host_abi()` is runtime-detected (`uname`): `arm64` →
`arm64-v8a`, `x86_64` → `x86_64`. Both translation units compile clean for
`x86_64` and `arm64` targets (syntax-checked); x64 *execution* of the JNI
bridge was not exercised on the arm64 dev host.

## Verification

- Host: `make -C tests/unit test_android && ./tests/unit/test_android`
  covers ZIP/AXML/DEX builders, the full VM (loops, objects, statics,
  arrays, strings, try/catch incl. multi-handler tables, packed-switch,
  long/float, invoke chains incl. `invoke-super` target-class semantics),
  Bundle/SharedPreferences persistence across VM instances, PackageManager,
  Integer/Long bit utilities, atomic holders, array `clone()`, the microG
  provider, APK v2 signing/verification and tamper detection
  (fixtures signed with OpenSSL at test time), and JNI (fixture library
  compiled at test time exercising exported symbols, `RegisterNatives`,
  float/double/long marshalling and a JNI→bytecode callback).
  `make test` (Python suite), `make lint`, and the CMake build of
  `finn-android` are clean; `make test-unit` currently stops at an
  unrelated in-progress Darwin test file (`test_darwin` cast error in
  `src/darwin/foundation.cpp`, concurrent work outside `src/android`).
- Runtime: `finn-android self-test`, plus `finn-android install|diagnose|run`
  against any local APK; `finn-android microg status` shows provider
  registration.
- Image: `base/mkfinniso` builds the tree (`make` + `make install`), which
  installs `finn-android` and its `.desktop`/MIME association into the image.
