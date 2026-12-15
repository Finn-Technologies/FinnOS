.DEFAULT_GOAL := all
CC       ?= cc
CXX      ?= c++
CXXFLAGS ?= -std=c++20 -O2 -g -Wall -Wextra -Wpedantic -Werror
SAN      ?= -fsanitize=address,undefined -fno-omit-frame-pointer

REGISTRY_SRCS = ../../src/session/app_registry.cpp \
                ../../src/compat/android_runner.cpp \
                ../../src/compat/appimage_runner.cpp \
                ../../src/compat/desktop_entry.cpp \
                ../../src/compat/linux_sandbox.cpp \
                ../../src/compat/macos_runner.cpp \
                ../../src/compat/ohos_runner.cpp \
                ../../src/compat/pe_icon.cpp \
                ../../src/compat/wine_runner.cpp \
                ../../src/compat/wine_prefix.cpp \
                ../../src/compat/msi_installer.cpp \
                ../../src/compat/windows_registry.cpp \
                ../../src/system/sys_files.cpp
include $(dir $(lastword $(MAKEFILE_LIST)))../../src/darwin/icu.mk
DARWIN_SRCS   = ../../src/darwin/plist.cpp \
                ../../src/darwin/framework_coverage.cpp \
                ../../src/darwin/icns.cpp \
                ../../src/darwin/installer.cpp \
                ../../src/darwin/objc_runtime.cpp \
                ../../src/darwin/libsystem.cpp \
                ../../src/darwin/foundation.cpp \
                ../../src/darwin/coregraphics.cpp \
                ../../src/darwin/swift_runtime.cpp \
                ../../src/darwin/swift_values.cpp \
                ../../src/darwin/compat_symbols.cpp \
                ../../src/darwin/main_nib.cpp \
                ../../src/darwin/asset_catalog.cpp \
                ../../src/darwin/lzfse.cpp \
                ../../src/darwin/appkit_layout.cpp \
                ../../src/darwin/appkit_grid.cpp \
                ../../src/darwin/appkit_toolbar.cpp \
                ../../src/darwin/appkit_bridge.cpp \
                ../../src/darwin/carbon_compat.cpp \
                ../../src/darwin/macho_loader.cpp \
                ../../src/darwin/swiftui/abi_metadata.cpp \
                ../../src/darwin/swiftui/swift_runtime_ext.cpp \
                ../../src/darwin/swiftui/views_and_scene.cpp \
                ../../src/darwin/swiftui/state_and_combine.cpp \
                ../../src/darwin/swiftui/registry.cpp \
                ../../src/darwin/swiftui/foundation_overlay.cpp \
                ../../src/darwin/swiftui/render_graph.cpp \
                ../../src/darwin/swiftui/stdlib_metadata.cpp \
                ../../src/darwin/swiftui/hashable.cpp \
                ../../src/darwin/late_frameworks.cpp \
                ../../src/darwin/workspace_shims.cpp \
                ../../src/compat/desktop_entry.cpp
OHOS_SRCS     = ../../src/ohos/zip_reader.cpp \
                ../../src/ohos/arkui_bridge.cpp \
                ../../src/ohos/arkui_declarative.cpp \
                ../../src/ohos/arkui_bytecode_ui.cpp \
                ../../src/ohos/abc_runtime.cpp \
                ../../src/ohos/ohos_installer.cpp \
                ../../src/compat/ohos_runner.cpp \
                ../../src/compat/desktop_entry.cpp
ANDROID_SRCS  = ../../src/android/zip_reader.cpp ../../src/android/android_format.cpp \
                ../../src/android/apk_format.cpp ../../src/android/dex_runtime.cpp \
                ../../src/android/art_bridge.cpp ../../src/android/ui_bridge.cpp \
                ../../src/android/android_installer.cpp \
                ../../src/android/apk_signature.cpp ../../src/android/dex_vm.cpp \
                ../../src/android/framework.cpp ../../src/android/framework_android.cpp \
                ../../src/android/microg_provider.cpp ../../src/android/jni_bridge.cpp \
                ../../src/compat/android_runner.cpp \
                ../../src/compat/desktop_entry.cpp
BINS          = test_app_registry test_animation test_spring test_compositor \
                test_display_modes test_session_client test_search test_compat test_windows_modules \
                test_darwin test_ohos test_android test_sys_files test_oobe \
                test_recovery test_bootloader test_efi_initrd test_store test_app_suggest test_shell_dock test_catalog_watch test_macos_menu_bar \
                test_accounts test_unlock_command test_login_session test_macbook_profile \
                test_apple_silicon_profile test_display_insets

# The host-only suite also runs on machines without Qt. Native build jobs
# provide Qt and exercise the same PDF and gallery controller used by Viewer.
ifneq ($(shell pkg-config --exists Qt6Gui 2>/dev/null && echo yes),)
ifeq ($(shell uname -s),Linux)
BINS += test_files_controller
test_files_controller: test_files_controller.cpp ../../apps/files/files_controller.cpp ../../apps/files/files_controller.hpp ../../src/session/client.cpp
	$(shell pkg-config --variable=libexecdir Qt6Core)/moc ../../apps/files/files_controller.hpp -o moc_files_controller.cpp
	$(CXX) $(CXXFLAGS) $(SAN) -fPIC -I../../src $(shell pkg-config --cflags Qt6Gui) -o $@ \
		test_files_controller.cpp ../../apps/files/files_controller.cpp moc_files_controller.cpp ../../src/session/client.cpp $(shell pkg-config --libs Qt6Gui)
endif
BINS += test_viewer_controller
ifneq ($(shell pkg-config --exists Qt6DBus 2>/dev/null && echo yes),)
BINS += test_notifications
NOTIF_SRCS = ../../src/shell/core/notification_model.cpp ../../src/shell/core/notification_service.cpp
NOTIF_HDRS = ../../src/shell/core/notification_model.hpp ../../src/shell/core/notification_service.hpp
test_notifications: test_notifications.cpp $(NOTIF_SRCS) $(NOTIF_HDRS)
	$(shell pkg-config --variable=libexecdir Qt6Core)/moc test_notifications.cpp -o test_notifications.moc
	$(shell pkg-config --variable=libexecdir Qt6Core)/moc ../../src/shell/core/notification_model.hpp -o moc_notification_model.cpp
	$(shell pkg-config --variable=libexecdir Qt6Core)/moc ../../src/shell/core/notification_service.hpp -o moc_notification_service.cpp
	$(CXX) $(CXXFLAGS) $(SAN) -fPIC -I. -I../../src $(shell pkg-config --cflags Qt6DBus) -o $@ \
		test_notifications.cpp $(NOTIF_SRCS) moc_notification_model.cpp moc_notification_service.cpp \
		$(shell pkg-config --libs Qt6DBus)
endif
test_viewer_controller: test_viewer_controller.cpp ../../apps/viewer/viewer_controller.cpp ../../apps/viewer/viewer_controller.hpp
	$(shell pkg-config --variable=libexecdir Qt6Core)/moc ../../apps/viewer/viewer_controller.hpp -o moc_viewer_controller.cpp
	$(CXX) $(CXXFLAGS) $(SAN) -fPIC -I../../src $(shell pkg-config --cflags Qt6Gui) -o $@ \
		test_viewer_controller.cpp ../../apps/viewer/viewer_controller.cpp moc_viewer_controller.cpp $(shell pkg-config --libs Qt6Gui)
endif

ifneq ($(shell pkg-config --exists Qt6Quick 2>/dev/null && echo yes),)
BINS += test_popover_blur
test_popover_blur: test_popover_blur.cpp ../../src/shell/popover_blur.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -fPIC -I../../src $(shell pkg-config --cflags Qt6Quick) -o $@ \
		test_popover_blur.cpp $(shell pkg-config --libs Qt6Quick)
endif

all: $(BINS)

test_app_registry: test_app_registry.cpp $(REGISTRY_SRCS) \
		../../src/session/app_registry.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_app_registry.cpp $(REGISTRY_SRCS)

test_animation: test_animation.cpp ../../src/ui/finn/animation.hpp \
		../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src/ui -o $@ test_animation.cpp

test_spring: test_spring.cpp ../../src/ui/finn/spring.hpp \
		../../src/ui/finn/animation.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src/ui -o $@ test_spring.cpp

test_shell_dock: test_shell_dock.cpp ../../src/shell/dock_rule.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_shell_dock.cpp

test_catalog_watch: test_catalog_watch.cpp ../../src/shell/catalog_watch.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_catalog_watch.cpp

test_macos_menu_bar: test_macos_menu_bar.cpp ../../src/common/macos_menu_bar.hpp \
		../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_macos_menu_bar.cpp

test_macbook_profile: test_macbook_profile.cpp ../../src/system/macbook_profile.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_macbook_profile.cpp

test_apple_silicon_profile: test_apple_silicon_profile.cpp ../../src/system/apple_silicon_profile.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_apple_silicon_profile.cpp

test_display_insets: test_display_insets.cpp ../../src/shell/display_insets.hpp ../../src/system/apple_silicon_profile.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_display_insets.cpp

test_compositor: test_compositor.cpp ../../src/common/pointer_tuning.hpp ../../src/comp/core/backdrop_crop.hpp ../../src/comp/core/finger_scroll.hpp \
		../../src/comp/core/surface_geometry.hpp \
		../../src/comp/core/snap_layout.hpp \
		../../src/comp/core/workspace_model.cpp \
		../../src/comp/core/workspace_model.hpp \
		../../src/comp/core/input_router.cpp \
		../../src/comp/core/input_router.hpp \
		../../src/comp/core/pointer_morph.cpp \
		../../src/comp/core/pointer_morph.hpp \
		../../src/comp/core/scene_stack.hpp \
		../../src/ui/finn/form_factor.hpp \
		../../src/ui/generated_tokens.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_compositor.cpp \
		../../src/comp/core/workspace_model.cpp \
		../../src/comp/core/input_router.cpp \
		../../src/comp/core/pointer_morph.cpp

test_display_modes: test_display_modes.cpp ../../src/system/display_modes.cpp \
		../../src/system/display_modes.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_display_modes.cpp \
		../../src/system/display_modes.cpp

test_accounts: test_accounts.cpp ../../src/system/accounts.cpp \
		../../src/system/accounts.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_accounts.cpp \
		../../src/system/accounts.cpp

test_unlock_command: test_unlock_command.cpp ../../src/shell/core/unlock_command.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_unlock_command.cpp
test_login_session: test_login_session.cpp ../../src/system/login_session.cpp \
		../../src/system/login_session.hpp ../../src/system/accounts.cpp \
		../../src/system/accounts.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_login_session.cpp \
		../../src/system/login_session.cpp ../../src/system/accounts.cpp

test_session_client: test_session_client.cpp ../../src/session/client.cpp \
		../../src/session/client.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_session_client.cpp \
		../../src/session/client.cpp

test_search: test_search.cpp ../../src/shell/search.cpp \
		../../src/shell/search.hpp ../../src/session/client.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_search.cpp \
		../../src/shell/search.cpp

WINDOWS_SRCS = ../../src/compat/wine_prefix.cpp \
               ../../src/compat/msi_installer.cpp \
               ../../src/compat/windows_registry.cpp \
               ../../src/compat/wine_runner.cpp \
               ../../src/compat/desktop_entry.cpp

COMPAT_SRCS = ../../src/compat/appimage_runner.cpp \
              ../../src/compat/desktop_entry.cpp \
              ../../src/compat/finnapp_installer.cpp \
              ../../src/compat/flatpak_installer.cpp \
              ../../src/compat/linux_app_probe.cpp \
              ../../src/compat/linux_sandbox.cpp \
              ../../src/compat/macos_runner.cpp \
              ../../src/compat/pe_icon.cpp \
              ../../src/compat/wine_runner.cpp \
              ../../src/compat/wine_prefix.cpp \
              ../../src/compat/msi_installer.cpp \
              ../../src/compat/windows_registry.cpp

test_compat: test_compat.cpp $(COMPAT_SRCS) \
		../../src/compat/appimage_runner.hpp \
		../../src/compat/elf_arch.hpp \
		../../src/compat/desktop_entry.hpp \
		../../src/compat/flatpak_installer.hpp \
		../../src/compat/linux_app_probe.hpp \
		../../src/compat/linux_sandbox.hpp \
		../../src/compat/macos_runner.hpp ../../src/compat/wine_runner.hpp \
		../../src/compat/wine_prefix.hpp ../../src/compat/msi_installer.hpp \
		../../src/compat/windows_registry.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_compat.cpp $(COMPAT_SRCS)

test_windows_modules: test_windows_modules.cpp $(WINDOWS_SRCS) \
		../../src/compat/wine_prefix.hpp ../../src/compat/msi_installer.hpp \
		../../src/compat/windows_registry.hpp ../../src/compat/wine_runner.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_windows_modules.cpp $(WINDOWS_SRCS)

test_darwin_msgsend.o: ../../src/darwin/objc_msgsend.S
	$(CC) -c -o $@ $<

test_darwin: test_darwin.cpp ../../src/darwin/asset_catalog.hpp ../../src/darwin/lzfse.hpp \
             ../../src/darwin/abi_geometry.hpp ../../src/darwin/compat_symbols.hpp ../../src/darwin/swift_runtime.hpp \
             ../../src/darwin/swift_values.hpp ../../src/darwin/swiftui/abi_metadata.hpp \
             ../../src/darwin/appkit_layout.hpp ../../src/darwin/appkit_grid.hpp \
             ../../src/darwin/appkit_path.hpp ../../src/darwin/appkit_toolbar.hpp \
             ../../src/darwin/appkit_bridge.hpp ../../src/darwin/carbon_compat.hpp \
             $(DARWIN_SRCS) test_darwin_msgsend.o
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src $(DARWIN_ICU_FLAGS) -o $@ test_darwin.cpp \
		$(DARWIN_SRCS) test_darwin_msgsend.o -lz -lpthread -ldl $(DARWIN_ICU_LIBS)

test_ohos: test_ohos.cpp $(OHOS_SRCS)
	$(MAKE) -C ../../src/ohos
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_ohos.cpp \
		$(OHOS_SRCS) -lz -lpthread -ldl

test_android: test_android.cpp $(ANDROID_SRCS)
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_android.cpp \
		$(ANDROID_SRCS) -lz -lpthread -ldl

test_sys_files: test_sys_files.cpp ../../src/system/sys_files.cpp \
		../../src/system/sys_files.hpp ../../src/system/guest_tools.cpp \
		../../src/system/guest_tools.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_sys_files.cpp \
		../../src/system/sys_files.cpp ../../src/system/guest_tools.cpp

test_oobe: test_oobe.cpp ../../src/shell/full_oobe_flow.cpp \
		../../src/shell/full_oobe_flow.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_oobe.cpp \
		../../src/shell/full_oobe_flow.cpp

test_recovery: test_recovery.cpp ../../src/recovery/recovery_engine.cpp \
		../../src/recovery/recovery_engine.hpp
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_recovery.cpp \
		../../src/recovery/recovery_engine.cpp

test_efi_initrd: test_efi_initrd.c $(wildcard ../../src/boot/*.[ch])
	$(CC) -std=c11 -O2 -g -Wall -Wextra -Werror -fshort-wchar -fno-builtin $(SAN) -o $@ $<

test_bootloader: test_bootloader.cpp ../../src/boot/bls_parser.c \
		../../src/boot/boot_ui.c ../../src/boot/fixel_medium.h ../../src/boot/bls_parser.h ../../src/boot/boot_ui.h
	$(CC) -std=c11 -O2 -g -Wall -Wextra -Werror $(SAN) -c -o bls_parser.o ../../src/boot/bls_parser.c
	$(CC) -std=c11 -O2 -g -Wall -Wextra -Werror $(SAN) -c -o boot_ui.o ../../src/boot/boot_ui.c
	$(CXX) $(CXXFLAGS) $(SAN) -I../../src -o $@ test_bootloader.cpp bls_parser.o boot_ui.o

STORE_SRCS = ../../apps/store/providers/protobuf_wire.cpp \
             ../../apps/store/providers/aurora_play_provider.cpp \
             ../../apps/store/providers/flathub_provider.cpp \
             ../../apps/store/providers/winget_provider.cpp \
             ../../apps/store/providers/curated_catalog.cpp

# GCC 16/libstdc++ mis-reports maybe-uninitialized inside <regex> internals
# at -O2. Probe the positive flag because GCC ignores unknown negative flags.
REGEX_WARNING := $(shell $(CXX) -Werror -Wmaybe-uninitialized -x c++ -fsyntax-only /dev/null 2>/dev/null && echo -Wno-maybe-uninitialized)
test_store: test_store.cpp $(STORE_SRCS)
	$(CXX) $(CXXFLAGS) $(SAN) $(REGEX_WARNING) -I../../apps/store -I../../src -o $@ test_store.cpp $(STORE_SRCS)

test_app_suggest: test_app_suggest.cpp ../../src/compat/app_suggest.cpp \
		../../src/compat/app_suggest.hpp ../../src/common/paths.hpp
	$(CXX) $(CXXFLAGS) $(SAN) $(REGEX_WARNING) -I../../src -o $@ test_app_suggest.cpp ../../src/compat/app_suggest.cpp

run: $(BINS)
ifneq ($(filter test_popover_blur,$(BINS)),)
	./test_popover_blur
endif
ifneq ($(filter test_files_controller,$(BINS)),)
	./test_files_controller
endif
ifneq ($(filter test_viewer_controller,$(BINS)),)
	./test_viewer_controller
endif
ifneq ($(filter test_notifications,$(BINS)),)
	./test_notifications
endif
	./test_app_registry
	./test_animation
	./test_spring
	./test_compositor
	./test_display_modes
	./test_accounts
	./test_unlock_command
	./test_login_session
	./test_session_client
	./test_search
	./test_compat
	./test_windows_modules
	LSAN_OPTIONS="suppressions=$(CURDIR)/lsan.supp:print_suppressions=0" ./test_darwin
	./test_ohos
	./test_android
	./test_sys_files
	./test_oobe
	./test_recovery
	./test_bootloader
	./test_efi_initrd
	./test_store
	./test_app_suggest
	./test_shell_dock
	./test_catalog_watch
	./test_macos_menu_bar
	./test_macbook_profile
	./test_apple_silicon_profile
	./test_display_insets
	python3 test_tokens.py

clean:
	rm -f $(BINS) test_darwin_msgsend.o moc_viewer_controller.cpp moc_files_controller.cpp

.PHONY: all run clean
