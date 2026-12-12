CXX      ?= c++
CC       ?= cc
CXXFLAGS ?= -O2 -g -Wall -Wextra -Wpedantic -Werror -std=c++20
include icu.mk
CXXFLAGS += -I.. $(DARWIN_ICU_FLAGS)
LDLIBS   += -lz -lpthread -ldl $(DARWIN_ICU_LIBS)

CXX_SRCS = main.cpp plist.cpp framework_coverage.cpp icns.cpp installer.cpp \
           objc_runtime.cpp libsystem.cpp foundation.cpp \
           coregraphics.cpp swift_runtime.cpp swift_values.cpp compat_symbols.cpp \
           main_nib.cpp asset_catalog.cpp lzfse.cpp appkit_layout.cpp appkit_grid.cpp appkit_toolbar.cpp appkit_bridge.cpp \
           macho_loader.cpp carbon_compat.cpp \
           swiftui/abi_metadata.cpp swiftui/swift_runtime_ext.cpp \
           swiftui/views_and_scene.cpp swiftui/state_and_combine.cpp \
           swiftui/registry.cpp \
           swiftui/foundation_overlay.cpp swiftui/render_graph.cpp swiftui/stdlib_metadata.cpp swiftui/hashable.cpp \
           late_frameworks.cpp workspace_shims.cpp \
           ../compat/desktop_entry.cpp
ASM_SRCS = objc_msgsend.S
HDRS     = macho_format.hpp plist.hpp framework_coverage.hpp icns.hpp installer.hpp \
           objc_runtime.hpp libsystem.hpp foundation.hpp \
           abi_geometry.hpp coregraphics.hpp swift_runtime.hpp swift_values.hpp compat_symbols.hpp \
           main_nib.hpp asset_catalog.hpp lzfse.hpp appkit_layout.hpp appkit_grid.hpp appkit_path.hpp appkit_toolbar.hpp \
           appkit_bridge.hpp carbon_compat.hpp macho_loader.hpp
BIN      = finn-darwin

PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin

all: $(BIN)

objc_msgsend.o: objc_msgsend.S
	$(CC) -c -o $@ $<

$(BIN): $(CXX_SRCS) objc_msgsend.o $(HDRS)
	$(CXX) $(CXXFLAGS) -o $@ $(CXX_SRCS) objc_msgsend.o $(LDLIBS)

install: $(BIN)
	install -Dm755 $(BIN) $(DESTDIR)$(BINDIR)/$(BIN)

clean:
	rm -f $(BIN) objc_msgsend.o

.PHONY: all install clean
