# FinnOS Apple Silicon Wayland session.
# DCP and simpledrm are display controllers. Only a bound GPU render node
# should advertise Apple graphics to clients. Leave Mesa driver choice alone.
export QT_QPA_PLATFORM=wayland
export QT_ENABLE_HIGHDPI_SCALING=1

unset FINN_APPLE_AGX_ACTIVE
for _finn_drm_uevent in /sys/class/drm/renderD*/device/uevent; do
    [ -r "$_finn_drm_uevent" ] || continue
    if grep -qE '^DRIVER=(asahi|aurora|apple-agx)(-g[0-9]+)?$' "$_finn_drm_uevent"; then
        export FINN_APPLE_AGX_ACTIVE=1
        break
    fi
done
unset _finn_drm_uevent
