# The desktop uses ICU for locale-dependent date patterns. A minimal
# development host can still build the explicit-format fallback.
DARWIN_ICU_LIBS := $(shell pkg-config --libs icu-i18n icu-uc 2>/dev/null)
ifneq ($(strip $(DARWIN_ICU_LIBS)),)
DARWIN_ICU_FLAGS := -DFINN_DARWIN_ICU=1 $(shell pkg-config --cflags icu-i18n icu-uc)
endif
