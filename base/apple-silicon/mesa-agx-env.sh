# FinnOS Apple Silicon session environment profile.
# Install to: /etc/profile.d/finn-apple-silicon.sh
#
# Configures Qt6 for native Wayland and Retina HiDPI scaling on Apple Silicon
# Macs, and probes /sys/class/drm/card*/device/uevent for an active Apple AGX /
# Asahi DRM driver before enabling AGX hints. Never forces Mesa AGX when the
# display is running on simpledrm / software rendering.

export QT_QPA_PLATFORM=wayland
export QT_ENABLE_HIGHDPI_SCALING=1

_finn_agx_active=0
for _finn_drm_uevent in /sys/class/drm/card*/device/uevent; do
    [ -r "$_finn_drm_uevent" ] || continue
    # Skip simpledrm / simple-framebuffer explicitly; only real Apple/Asahi DRM
    # drivers qualify for AGX acceleration hints.
    if grep -qiE 'simple-framebuffer|simpledrm' "$_finn_drm_uevent" 2>/dev/null; then
        continue
    fi
    if grep -qiE '^(DRIVER|OF_COMPATIBLE)=.*(apple|asahi)' "$_finn_drm_uevent" 2>/dev/null; then
        _finn_agx_active=1
        break
    fi
done

if [ "$_finn_agx_active" = 1 ]; then
    export FINN_APPLE_AGX_ACTIVE=1
fi

unset _finn_agx_active _finn_drm_uevent
