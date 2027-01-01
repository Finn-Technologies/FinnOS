BUILD_DIR ?= build
CXX       ?= c++
PREFIX    ?= /usr/local
DESTDIR   ?=
FINN_NATIVE ?= 0
SDK_APPS := settings files terminal deepsystem notes store viewer monitor calculator archive capture
SDK_PACKAGES := -p finn-native-apps -p finn-deepsystem-native -p finn-settings-native -p finn-calculator-native
CARGO_TARGET_DIR ?= $(CURDIR)/rust/target
VM        ?= finn@10.211.55.6
CURSOR_BACKEND ?= auto
CMAKE_FLAGS ?= -DCMAKE_BUILD_TYPE=Release -DQT_NO_PRIVATE_MODULE_WARNING=ON

# Reject an unsafe root before the regular install can modify the host.
ifneq ($(filter install-native,$(MAKECMDGOALS))$(if $(filter 1,$(FINN_NATIVE)),$(filter install,$(MAKECMDGOALS))),)
ifneq ($(PREFIX),/usr/local)
$(error Native executable paths in assets/apps.registry require PREFIX=/usr/local)
endif
ifeq ($(strip $(DESTDIR)),)
$(error Set DESTDIR to a staged FinnOS root)
endif
ifneq ($(shell python3 -c 'from pathlib import Path; import sys; root=Path(sys.argv[1]).resolve(); print(int(root.parent != root and all((root / p).resolve().is_relative_to(root) for p in ("usr/local/bin","usr/share/finn","usr/share/fonts/OTF"))))' "$(DESTDIR)"),1)
$(error Unsafe native installation root)
endif
endif

.PHONY: all configure ui qtplugin compositor session boot darwin ohos android shell apps tools \
        login-auth test test-unit bench check lint install install-udev-rules clean deploy help

all: session configure
	cmake --build $(BUILD_DIR)

configure: $(BUILD_DIR)/CMakeCache.txt

$(BUILD_DIR)/CMakeCache.txt: CMakeLists.txt src/comp/CMakeLists.txt src/ui/CMakeLists.txt \
		src/qtplugin/CMakeLists.txt src/shell/CMakeLists.txt \
		apps/CMakeLists.txt tools/CMakeLists.txt
	cmake -S . -B $(BUILD_DIR) -G Ninja -DCMAKE_INSTALL_PREFIX=$(PREFIX) $(CMAKE_FLAGS)

ui: configure
	cmake --build $(BUILD_DIR) --target finnui finnui_qml

qtplugin: configure
	cmake --build $(BUILD_DIR) --target finnplatformtheme finnstyle

compositor: configure
	cmake --build $(BUILD_DIR) --target finn-comp

session:
	$(MAKE) -C src/session

boot:
	$(MAKE) -C src/boot

darwin:
	$(MAKE) -C src/darwin

ohos:
	$(MAKE) -C src/ohos

android:
	bash -n scripts/finn-apklayer-setup
	$(MAKE) -C tests/unit test_android
	./tests/unit/test_android

shell: configure
	cmake --build $(BUILD_DIR) --target finn-shell

apps: configure
	cmake --build $(BUILD_DIR) --target \
		finn-wallpaper finn-files finn-settings finn-terminal \
		finn-notes finn-store finn-viewer finn-monitor \
		finn-calculator finn-deepsystem finn-archive finn-capture \
		finn-greeter recovery-mode finn-oobe

tools: configure
	cmake --build $(BUILD_DIR) --target $(if $(filter Linux,$(shell uname -s)),finn-mcp) finn-open finn-cursors finn-display finn-accounts

# A separate target: a host without libpam configures with the target absent,
# and `make tools` must still succeed there.
login-auth: configure
	cmake --build $(BUILD_DIR) --target finn-login-auth

# The host suite: the registry, the tokens and the base image wiring. It needs
# no display and no device.
test:
	$(MAKE) -C tests

test-unit:
	$(MAKE) -C tests/unit run
ifeq ($(shell uname -s),Linux)
	@if command -v cmake >/dev/null && command -v python3 >/dev/null && \
	    pkg-config --exists Qt6Test Qt6Widgets Qt6Network 2>/dev/null; then \
		cmake -S tests/deepsystem -B $(BUILD_DIR)/deepsystem-tests && \
		cmake --build $(BUILD_DIR)/deepsystem-tests && \
		ctest --test-dir $(BUILD_DIR)/deepsystem-tests --output-on-failure; \
	else \
		echo "Skipping DeepSystem tests (requires CMake, Python 3 and Qt 6 development packages)"; \
	fi
	@if command -v cmake >/dev/null && command -v cups-config >/dev/null && \
	    pkg-config --exists Qt6Test Qt6Quick Qt6Pdf Qt6Svg Qt6Widgets libqpdf 2>/dev/null; then \
		cmake -S tests/printing -B $(BUILD_DIR)/printing-tests && \
		cmake --build $(BUILD_DIR)/printing-tests && \
		ctest --test-dir $(BUILD_DIR)/printing-tests --output-on-failure; \
	else \
		echo "Skipping printing tests (requires CMake, Qt 6, CUPS and qpdf development packages)"; \
	fi
endif

# Host-only microbenchmark of the shell shadow blur. It needs no Qt, so it can
# run where the compositor/UI cannot be built. See docs/performance.md.
bench:
	mkdir -p $(BUILD_DIR)
	$(CXX) -std=c++20 -O2 -Wall -Wextra -Isrc -o $(BUILD_DIR)/blur_bench bench/blur_bench.cpp
	$(BUILD_DIR)/blur_bench

check: test test-unit

lint:
	@scripts/lint.sh
	@./tools/check-branding.sh
	@./tools/check-app-alternatives.py

install-udev-rules:
	install -d -m755 "$(DESTDIR)/etc/udev/rules.d"
	install -m644 base/airootfs/etc/udev/rules.d/*.rules "$(DESTDIR)/etc/udev/rules.d/"
	# The former rule runs last and would reclaim touchpads even in Recovery.
	@legacy="$(DESTDIR)/etc/udev/rules.d/99-finn-touchpad.rules"; \
	if [ -f "$$legacy" ] && [ ! -L "$$legacy" ] && \
	   [ "$$(sha256sum < "$$legacy" | cut -d' ' -f1)" = 5f57bbe7adec712e30f58aa2f24972e8d40de1782ccfef0fcdf9ad4ef5cab438 ]; then \
		mv -n "$$legacy" "$$legacy.disabled"; \
	fi

install: all install-udev-rules
	install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-network.rules \
		$(DESTDIR)/etc/polkit-1/rules.d/50-finn-network.rules
	install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-media.rules \
		$(DESTDIR)/etc/polkit-1/rules.d/50-finn-media.rules
	$(MAKE) -C src/session install PREFIX=$(PREFIX) DESTDIR=$(DESTDIR)
	DESTDIR=$(DESTDIR) cmake --install $(BUILD_DIR) --prefix $(PREFIX)
ifeq ($(FINN_NATIVE),1)
	$(MAKE) install-native
endif
	./scripts/install-elaris.sh "$(DESTDIR)$(PREFIX)"
	install -d $(DESTDIR)/usr/share/finn
	install -m644 assets/apps.registry $(DESTDIR)/usr/share/finn/apps.registry
	install -m644 assets/app-alternatives.tsv $(DESTDIR)/usr/share/finn/app-alternatives.tsv
	install -m644 VERSION $(DESTDIR)/usr/share/finn/version
	install -d $(DESTDIR)/usr/share/finn/sdk/template
	cp -r sdk/template/. $(DESTDIR)/usr/share/finn/sdk/template/
	install -d $(DESTDIR)/usr/share/finn/icons
	install -m644 assets/icons/shell/*.svg assets/icons/apps/*.svg \
		$(DESTDIR)/usr/share/finn/icons/
	install -d $(DESTDIR)/usr/share/finn/models
	install -m644 assets/models/*.glb $(DESTDIR)/usr/share/finn/models/
	install -d $(DESTDIR)/usr/share/finn/pointers
	install -m644 assets/pointers/*.svg $(DESTDIR)/usr/share/finn/pointers/
	$(MAKE) cursor-themes
	install -d $(DESTDIR)/usr/share/finn/wallpaper
	rm -f $(DESTDIR)/usr/share/finn/wallpaper/setup.webp
	install -m644 assets/wallpaper/default.webp \
		$(DESTDIR)/usr/share/finn/wallpaper/
	install -d $(DESTDIR)/usr/share/fonts/OTF
	install -m644 assets/fonts/FixelDisplay/*.otf $(DESTDIR)/usr/share/fonts/OTF/
	install -d $(DESTDIR)/usr/share/themes/FinnOS/gtk-3.0 $(DESTDIR)/usr/share/themes/FinnOS/gtk-4.0
	install -m644 assets/themes/FinnOS/index.theme $(DESTDIR)/usr/share/themes/FinnOS/index.theme
	install -m644 assets/themes/FinnOS/gtk-3.0/gtk.css assets/themes/FinnOS/gtk-3.0/gtk-dark.css \
		$(DESTDIR)/usr/share/themes/FinnOS/gtk-3.0/
	install -m644 assets/themes/FinnOS/gtk-4.0/gtk.css assets/themes/FinnOS/gtk-4.0/gtk-dark.css \
		$(DESTDIR)/usr/share/themes/FinnOS/gtk-4.0/
	install -d $(DESTDIR)/etc/gtk-3.0 $(DESTDIR)/etc/gtk-4.0
	printf '[Settings]\ngtk-theme-name=FinnOS\ngtk-decoration-layout=:maximize,minimize,close\ngtk-font-name=Fixel Display 10.5\n' \
		> $(DESTDIR)/etc/gtk-3.0/settings.ini
	printf '[Settings]\ngtk-theme-name=FinnOS\ngtk-decoration-layout=:maximize,minimize,close\ngtk-font-name=Fixel Display 10.5\n' \
		> $(DESTDIR)/etc/gtk-4.0/settings.ini
	install -d $(DESTDIR)$(PREFIX)/bin
	install -m755 $(BUILD_DIR)/tools/finn-display $(DESTDIR)$(PREFIX)/bin/finn-display
	install -m755 tools/finn-guest-tools $(DESTDIR)$(PREFIX)/bin/finn-guest-tools
	install -m755 tools/finn-apple-wifi $(DESTDIR)$(PREFIX)/bin/finn-apple-wifi
	install -m755 tools/finn-macbook-setup $(DESTDIR)$(PREFIX)/bin/finn-macbook-setup
	install -m755 tools/finn-t2-firmware $(DESTDIR)$(PREFIX)/bin/finn-t2-firmware
	install -d $(DESTDIR)$(PREFIX)/share/finn
	install -m644 base/apple-silicon/mkinitcpio-apple-silicon.conf base/apple-silicon/mesa-agx-env.sh $(DESTDIR)$(PREFIX)/share/finn/
	install -m755 tools/finn-apple-silicon-setup $(DESTDIR)$(PREFIX)/bin/finn-apple-silicon-setup
	install -m755 tools/finn-16k-audit $(DESTDIR)$(PREFIX)/bin/finn-16k-audit
	install -m755 tools/finn-sdk $(DESTDIR)$(PREFIX)/bin/finn-sdk
	install -m755 tools/finn-win $(DESTDIR)$(PREFIX)/bin/finn-win
	install -m755 tools/finn-emulator $(DESTDIR)$(PREFIX)/bin/finn-emulator
	install -m755 tools/finn-xdg-open $(DESTDIR)$(PREFIX)/bin/xdg-open
	install -d $(DESTDIR)$(PREFIX)/libexec
	install -m755 tools/finn-oobe-apply $(DESTDIR)$(PREFIX)/libexec/finn-oobe-apply
	install -d $(DESTDIR)$(PREFIX)/share/applications $(DESTDIR)/usr/share/applications $(DESTDIR)/etc/xdg
	for d in elaris.desktop finn-files.desktop finn-viewer.desktop finn-notes.desktop finn-archive.desktop \
	         finn-win.desktop finn-flatpak.desktop finn-darwin.desktop finn-ohos.desktop finn-android.desktop; do \
		install -m644 "assets/$$d" "$(DESTDIR)$(PREFIX)/share/applications/$$d"; \
		install -m644 "assets/$$d" "$(DESTDIR)/usr/share/applications/$$d"; \
	done
	install -m644 assets/mimeapps.list $(DESTDIR)/usr/share/applications/mimeapps.list
	install -m644 assets/mimeapps.list $(DESTDIR)/etc/xdg/mimeapps.list
	install -d $(DESTDIR)/usr/share/mime/packages
	install -m644 assets/finnos-mime.xml $(DESTDIR)/usr/share/mime/packages/finnos-mime.xml
	install -d $(DESTDIR)/usr/share/xdg-desktop-portal
	install -m644 assets/finnos-portals.conf $(DESTDIR)/usr/share/xdg-desktop-portal/finnos-portals.conf
	install -m644 assets/finnos-portals.conf $(DESTDIR)/usr/share/xdg-desktop-portal/portals.conf
	@if [ -z "$(DESTDIR)" ] && command -v update-desktop-database >/dev/null 2>&1; then \
		update-desktop-database -q /usr/share/applications $(PREFIX)/share/applications 2>/dev/null || true; \
	fi
	@if [ -z "$(DESTDIR)" ] && command -v update-mime-database >/dev/null 2>&1; then \
		update-mime-database /usr/share/mime 2>/dev/null || true; \
	fi
	install -m755 src/ota/finn-update $(DESTDIR)$(PREFIX)/bin/finn-update
	install -m755 ota/install-trust-key $(DESTDIR)$(PREFIX)/bin/finn-ota-trust-key
	@if [ -f ota/finnos-ota-pubkey.pem ]; then \
		install -d -m755 $(DESTDIR)/etc/finn/ota; \
		install -m644 ota/finnos-ota-pubkey.pem $(DESTDIR)/etc/finn/ota/pubkey.pem; \
	fi
	install -d $(DESTDIR)$(PREFIX)/bin/finn_ota
	install -m644 src/ota/finn_ota/*.py $(DESTDIR)$(PREFIX)/bin/finn_ota/
	install -d $(DESTDIR)/usr/share/finn/ota
	install -m644 ota/grub-ab.cfg $(DESTDIR)/usr/share/finn/ota/grub-ab.cfg
	@if [ -f src/boot/finn-bootx64.efi ] || [ -f src/boot/finn-bootaa64.efi ]; then \
		install -d $(DESTDIR)/usr/share/finn/boot; \
		[ -f src/boot/finn-bootx64.efi ] && install -m644 src/boot/finn-bootx64.efi $(DESTDIR)/usr/share/finn/boot/finn-bootx64.efi || true; \
		[ -f src/boot/finn-bootaa64.efi ] && install -m644 src/boot/finn-bootaa64.efi $(DESTDIR)/usr/share/finn/boot/finn-bootaa64.efi || true; \
	fi
	install -d $(DESTDIR)$(PREFIX)/libexec
	install -m755 tools/finn-touch-id tools/finn-touch-id-ready $(DESTDIR)$(PREFIX)/libexec/
	install -m755 tools/finn-growfs $(DESTDIR)$(PREFIX)/libexec/finn-growfs
	install -d $(DESTDIR)/usr/lib/systemd/system
	install -m644 base/finn-update-check.service \
		$(DESTDIR)/usr/lib/systemd/system/finn-update-check.service
	install -m644 base/finn-update-check.timer \
		$(DESTDIR)/usr/lib/systemd/system/finn-update-check.timer
	install -m644 base/finn-boot-health.service \
		$(DESTDIR)/usr/lib/systemd/system/finn-boot-health.service
	install -m644 base/finn-growfs.service \
		$(DESTDIR)/usr/lib/systemd/system/finn-growfs.service
	install -m644 base/finn-macbook-quirks.service \
		$(DESTDIR)/usr/lib/systemd/system/finn-macbook-quirks.service
	install -m644 base/finn-apple-silicon-quirks.service \
		$(DESTDIR)/usr/lib/systemd/system/finn-apple-silicon-quirks.service
	install -d $(DESTDIR)/etc/libinput
	install -m644 base/airootfs/etc/libinput/local-overrides.quirks \
		$(DESTDIR)/etc/libinput/local-overrides.quirks
	install -d $(DESTDIR)/usr/bin
	ln -sf $(PREFIX)/bin/finn-display $(DESTDIR)/usr/bin/finn-display
	ln -sf $(PREFIX)/bin/finn-guest-tools $(DESTDIR)/usr/bin/finn-guest-tools
	ln -sf $(PREFIX)/bin/finn-sdk $(DESTDIR)/usr/bin/finn-sdk
	@if [ -x "$(DESTDIR)$(PREFIX)/bin/finn-mcp" ]; then ln -sf $(PREFIX)/bin/finn-mcp $(DESTDIR)/usr/bin/finn-mcp; fi
	ln -sf $(PREFIX)/bin/finn-open $(DESTDIR)/usr/bin/finn-open
	ln -sf $(PREFIX)/bin/finn-cursors $(DESTDIR)/usr/bin/finn-cursors
	ln -sf $(PREFIX)/bin/finn-win $(DESTDIR)/usr/bin/finn-win
	ln -sf $(PREFIX)/bin/finn-emulator $(DESTDIR)/usr/bin/finn-emulator
	ln -sf $(PREFIX)/bin/finn-darwin $(DESTDIR)/usr/bin/finn-darwin
	ln -sf $(PREFIX)/bin/finn-ohos $(DESTDIR)/usr/bin/finn-ohos
	@if [ -z "$(DESTDIR)" ] && [ -w /etc/ld.so.conf.d ]; then \
		printf '%s\n' "$(PREFIX)/lib" > /etc/ld.so.conf.d/finn.conf; \
		ldconfig 2>/dev/null || true; \
	fi

deploy:
	FINN_HOST=$(VM) vm/deploy.sh

clean:
	rm -rf $(BUILD_DIR)
	$(MAKE) -C src/comp clean
	$(MAKE) -C src/session clean
	$(MAKE) -C src/darwin clean
	$(MAKE) -C src/ohos clean
	$(MAKE) -C tests/unit clean
	rm -rf tests/__pycache__ tools/__pycache__

help:
	@echo "targets: all ui qtplugin compositor session darwin ohos android shell apps tools test test-unit lint install deploy clean rust-test rust-settings rust-preview rust-apps install-native"

.PHONY: rust-test rust-settings rust-build rust-shell rust-apps rust-tools install-native rust-apps-gtk
rust-test:
	cargo test --manifest-path rust/Cargo.toml --workspace

rust-build:
	cargo build --manifest-path rust/Cargo.toml --release --workspace

rust-shell:
	cargo build --manifest-path rust/Cargo.toml --release -p finn-shell-rs

rust-apps:
	cargo build --locked --manifest-path rust/Cargo.toml --release --target-dir "$(CARGO_TARGET_DIR)" \
		$(SDK_PACKAGES) --features finn-settings-native/sdk-preferences

# Install to a disposable image root. Keep the system registry and direct
# executable paths identical for desktop files, the broker and finn-open.
install-native: rust-apps
	cargo build --locked --manifest-path rust/Cargo.toml --release --target-dir "$(CARGO_TARGET_DIR)" \
		-p finn-shell-rs --features gtk-layer-shell
	@set -e; bin="$(DESTDIR)$(PREFIX)/bin"; mkdir -p "$$bin"; \
	for app in $(SDK_APPS); do \
		src="$(CARGO_TARGET_DIR)/release/finn-$$app-native"; \
		if [ -f "$$bin/finn-$$app" ] && [ ! -e "$$bin/finn-$$app-classic" ] && \
		   [ ! -e "$$bin/.finn-sdk-installed" ] && ! cmp -s "$$src" "$$bin/finn-$$app"; then \
			install -m755 "$$bin/finn-$$app" "$$bin/finn-$$app-classic"; \
		fi; \
		install -m755 "$$src" "$$bin/finn-$$app"; \
	done; touch "$$bin/.finn-sdk-installed"
	# The login-managed shell still owns session locking and notifications.
	install -m755 "$(CARGO_TARGET_DIR)/release/finn-shell-rs" "$(DESTDIR)$(PREFIX)/bin/finn-shell-rs"
	install -Dm644 assets/apps.registry "$(DESTDIR)/usr/share/finn/apps.registry"
	install -d "$(DESTDIR)/usr/share/fonts/OTF"
	install -m644 assets/fonts/FixelDisplay/*.otf "$(DESTDIR)/usr/share/fonts/OTF/"

rust-apps-gtk:
	cargo build --manifest-path rust/Cargo.toml --release \
		-p finn-settings -p finn-files -p finn-terminal -p finn-monitor \
		-p finn-notes -p finn-calculator -p finn-viewer -p finn-archive \
		-p finn-store -p finn-capture -p finn-deepsystem

rust-tools:
	cargo build --manifest-path rust/Cargo.toml --release -p finn-tools-rs -p finn-session-client -p finn-comp-rs

rust-settings:
	cargo run --manifest-path rust/Cargo.toml --locked -p finn-settings-rs

APP ?= desktop
.PHONY: rust-preview
rust-preview:
	cargo build --manifest-path rust/Cargo.toml --locked --workspace
	rust/target/debug/finn-desktop-rs "$(APP)"

# Native image builders can use a pre-fetched, locked Cargo workspace offline.
# Keep the Qt generator available on fresh builders and recovery-only images.
.PHONY: cursor-themes
cursor-themes:
	install -d "$(DESTDIR)/usr/share/icons"
	@case "$(CURSOR_BACKEND)" in auto|rust|qt) ;; *) echo "Use CURSOR_BACKEND=auto, rust or qt" >&2; exit 2;; esac; \
	if [ "$(CURSOR_BACKEND)" != qt ] && command -v cargo >/dev/null && \
	   cargo run --offline --locked --manifest-path rust/Cargo.toml -p finn-tools-rs \
	     --bin finn-cursors -- assets/pointers "$(DESTDIR)/usr/share/icons"; then \
	    echo "Generated cursor themes with Rust"; \
	elif [ "$(CURSOR_BACKEND)" = rust ]; then \
	    echo "Rust cursor generation failed" >&2; exit 1; \
	else \
	    QT_QPA_PLATFORM=offscreen "$(BUILD_DIR)/tools/finn-cursors" assets/pointers "$(DESTDIR)/usr/share/icons"; \
	fi
