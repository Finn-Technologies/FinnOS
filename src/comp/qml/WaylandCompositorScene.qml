import QtQuick
import QtQuick.Window
import QtWayland.Compositor
import QtWayland.Compositor.XdgShell
import FinnUI 1.0
import FinnComp 1.0

// Real Linux Qt 6 Wayland Compositor Scene Graph for finn-comp.
// Renders live Wayland client buffers (ShellSurfaceItem) across our strict
// 8-layer stacking order with 120 Hz spring window choreography.
Window {
    id: outputWindow
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : (Screen.width > 0 ? Screen.width : 1280)
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : (Screen.height > 0 ? Screen.height : 832)
    visible: true
    color: FinnComp.darkTheme ? "#0B0E14" : "#E8EEF7"
    title: "FinnOS Compositor"

    readonly property real uiScale: FinnComp.uiScale
    readonly property int ssdBarHeight: Math.round(36 * uiScale)
    // Single canonical window corner radius matching Start Menu & Taskbar pills (FinnTheme.radiusLg)
    readonly property int appWindowRadius: Math.round(FinnTheme.radiusLg * uiScale)

    onWidthChanged: FinnComp.setOutputSize(width, height)
    onHeightChanged: FinnComp.setOutputSize(width, height)
    Component.onCompleted: FinnComp.setOutputSize(width, height)

    Item {
        id: zoomedScene
        x: FinnComp.screenZoomX
        y: FinnComp.screenZoomY
        width: outputWindow.width
        height: outputWindow.height
        transformOrigin: Item.TopLeft
        scale: FinnComp.screenZoom
    }

    // Layer 0 + 1000: Background wallpaper fallback
    Image {
        parent: zoomedScene
        anchors.fill: parent
        z: 1000
        source: FinnTheme.wallpaperUrl
        fillMode: Image.PreserveAspectCrop
        smooth: true
        asynchronous: true
        cache: true
    }

    Rectangle {
        parent: zoomedScene
        anchors.fill: parent
        z: 1001
        color: "#090B10"
        opacity: FinnComp.wallpaperDimOpacity
    }

    // Overview subtle backdrop dim
    Rectangle {
        parent: zoomedScene
        anchors.fill: parent
        z: 2900
        visible: opacity > 0.01
        opacity: FinnComp.overviewActive ? 0.42 : 0.0
        color: "#0B0E14"
        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: FinnComp.overviewActive ? FinnTheme.motionScrimIn : FinnTheme.motionScrimOut
                easing.type: FinnComp.overviewActive ? Easing.OutCubic : Easing.InCubic
            }
        }
    }

    // Layer 3000 & 5000: Managed Live Wayland Client Surfaces
    Repeater {
        parent: zoomedScene
        model: FinnCompWindows
        delegate: Item {
            id: winDelegate
            visible: winOpacity > 0.01 && (desktopIndex < 0 || desktopIndex === FinnComp.currentDesktop)
            x: fullscreen ? 0 : winX
            y: fullscreen ? 0 : winY
            width: fullscreen ? outputWindow.width : winWidth
            height: fullscreen ? outputWindow.height : winHeight
            z: zIndex
            opacity: winOpacity
            scale: winScale
            transformOrigin: Item.Center

            // Detect clients that draw their own transparent CSD shadow margins via
            // xdg_surface.set_window_geometry (e.g. GTK4/libadwaita) so we never
            // render a frosted backdrop rectangle behind transparent shadow padding.
            // Check only non-zero origin offsets (x/y > 0) so transient 1-frame
            // buffer-vs-geometry size deltas during interactive resize never hide
            // the live behind-window blur.
            readonly property real surfHiDpiScaleX: (surfaceObject && surfaceObject.surface &&
                surfaceObject.surface.destinationSize.width > 0 &&
                surfaceObject.surface.bufferSize.width > surfaceObject.surface.destinationSize.width)
                ? (surfaceObject.surface.bufferSize.width / surfaceObject.surface.destinationSize.width)
                : ((surfaceObject && surfaceObject.surface && surfaceObject.surface.bufferScale > 1)
                    ? surfaceObject.surface.bufferScale : 1.0)
            readonly property real surfHiDpiScaleY: (surfaceObject && surfaceObject.surface &&
                surfaceObject.surface.destinationSize.height > 0 &&
                surfaceObject.surface.bufferSize.height > surfaceObject.surface.destinationSize.height)
                ? (surfaceObject.surface.bufferSize.height / surfaceObject.surface.destinationSize.height)
                : ((surfaceObject && surfaceObject.surface && surfaceObject.surface.bufferScale > 1)
                    ? surfaceObject.surface.bufferScale : 1.0)
            readonly property bool isHiDpiBuffered: surfHiDpiScaleX > 1.05 || surfHiDpiScaleY > 1.05
            readonly property rect xdgGeomRaw: (surfaceObject && surfaceObject.windowGeometry !== undefined)
                ? surfaceObject.windowGeometry : Qt.rect(0, 0, 0, 0)
            readonly property rect xdgGeom: Qt.rect(
                Math.round(xdgGeomRaw.x * surfHiDpiScaleX),
                Math.round(xdgGeomRaw.y * surfHiDpiScaleY),
                Math.round(xdgGeomRaw.width * surfHiDpiScaleX),
                Math.round(xdgGeomRaw.height * surfHiDpiScaleY))
            readonly property bool hasCsdShadowMargin: xdgGeom.width > 0 && xdgGeom.height > 0 &&
                (xdgGeom.x > 0 || xdgGeom.y > 0)

            // Real-time behind-window backdrop blur: rendered ONLY for windows whose
            // committed buffer actually has translucent interior glass (or SSD chrome),
            // clipped to their exact content inset and measured physical corner radius
            // so opaque apps (e.g. Prism Launcher, third-party apps) and HiDPI rounded
            // corners never show a blurred halo or corner ring.
            CompositorBackdrop {
                visible: !fullscreen && (wantsBackdropBlur || serverDecorated)
                x: serverDecorated ? 0 : Math.max(backdropInsetLeft, winDelegate.hasCsdShadowMargin ? winDelegate.xdgGeom.x : 0)
                y: serverDecorated ? 0 : Math.max(backdropInsetTop, winDelegate.hasCsdShadowMargin ? winDelegate.xdgGeom.y : 0)
                width: serverDecorated
                    ? parent.width
                    : Math.max(0, (winDelegate.hasCsdShadowMargin ? Math.min(parent.width, winDelegate.xdgGeom.x + winDelegate.xdgGeom.width) : parent.width) - x - backdropInsetRight)
                height: serverDecorated
                    ? parent.height
                    : Math.max(0, (winDelegate.hasCsdShadowMargin ? Math.min(parent.height, winDelegate.xdgGeom.y + winDelegate.xdgGeom.height) : parent.height) - y - backdropInsetBottom)
                z: -2
                server: FinnComp
                windowId: model.windowId
                screenX: winDelegate.x + x
                screenY: winDelegate.y + y
                radius: maximized ? 0 : outputWindow.appWindowRadius
                backdropVersion: FinnComp.backdropVersion
            }

            // Soft elevation shadow behind SSD windows (separate from the flush frame
            // so CompositorBackdrop and RoundedClip remain aligned pixel-for-pixel).
            FinnSquircle {
                visible: serverDecorated && !fullscreen && !maximized
                anchors.fill: parent
                anchors.margins: -6
                z: -3
                radius: outputWindow.appWindowRadius
                color: "transparent"
                borderWidth: 0
                specularRim: false
                shadow: true
                shadowAlpha: focused ? (FinnTheme.dark ? 44 : 26) : (FinnTheme.dark ? 22 : 12)
            }

            // SSD chrome matching FinnApplicationWindow: subtle 0.75dp hairline border,
            // frosted bone headerbar, and FinnWindowControls pill ([maximize][minimize][close]).
            // shadow: false keeps the painted squircle flush with winDelegate bounds (zero 6px
            // shadow inset), matching CompositorBackdrop and RoundedClip pixel-for-pixel.
            FinnSquircle {
                visible: serverDecorated && !fullscreen
                anchors.fill: parent
                radius: maximized ? 0 : outputWindow.appWindowRadius
                color: FinnTheme.withAlpha(FinnTheme.bone, focused ? 0.92 : 0.86)
                borderColor: focused
                    ? (FinnTheme.dark ? "#24FFFFFF" : "#18000000")
                    : FinnTheme.hairSoft
                borderWidth: 0.75 * outputWindow.uiScale
                specularRim: !maximized && focused
                shadow: false
            }

            Item {
                visible: serverDecorated && !fullscreen
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                height: outputWindow.ssdBarHeight
                z: 4

                // Translucent frosted FinnOS headerbar fill (kept opaque when topCropPx > 0
                // so cropped legacy Win32 captions never bleed through).
                FinnSquircle {
                    anchors.fill: parent
                    topLeftRadius: maximized ? 0 : outputWindow.appWindowRadius
                    topRightRadius: maximized ? 0 : outputWindow.appWindowRadius
                    bottomLeftRadius: 0
                    bottomRightRadius: 0
                    color: topCropPx > 0
                        ? FinnTheme.bone
                        : FinnTheme.withAlpha(FinnTheme.bone, focused ? (FinnTheme.dark ? 0.84 : 0.86) : (FinnTheme.dark ? 0.76 : 0.80))
                    borderWidth: 0
                    specularRim: false
                    shadow: false
                }

                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    onPressed: function(mouse) {
                        if (mouse.button === Qt.RightButton) {
                            ssdTitleMenu.openAt(mouse.x, mouse.y, [
                                { id: "minimize", label: qsTranslate("FinnOS", "Minimize") },
                                { id: "maximize", label: model.maximized ? qsTranslate("FinnOS", "Restore") : qsTranslate("FinnOS", "Maximize") },
                                { separator: true },
                                { id: "close", label: qsTranslate("FinnOS", "Close"), danger: true }
                            ])
                            return
                        }
                        FinnComp.startWindowMove(windowId)
                    }
                    onDoubleClicked: function(mouse) {
                        if (mouse.button === Qt.LeftButton) {
                            FinnComp.toggleMaximize(windowId)
                        }
                    }
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: Math.round(14 * outputWindow.uiScale)
                    anchors.right: ssdControlsWrap.left
                    anchors.rightMargin: Math.round(10 * outputWindow.uiScale)
                    anchors.verticalCenter: parent.verticalCenter
                    text: title
                    color: focused ? FinnTheme.ink : FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: Math.round(13 * outputWindow.uiScale)
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }

                Item {
                    id: ssdControlsWrap
                    anchors.right: parent.right
                    anchors.rightMargin: Math.round(6 * outputWindow.uiScale)
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(88 * outputWindow.uiScale)
                    height: Math.round(28 * outputWindow.uiScale)
                    opacity: focused ? 1.0 : 0.74

                    FinnWindowControls {
                        anchors.centerIn: parent
                        scale: outputWindow.uiScale
                        maximized: model.maximized || model.fullscreen
                        onMinimizeRequested: FinnComp.minimizeWindow(windowId)
                        onMaximizeRequested: FinnComp.toggleMaximize(windowId)
                        onCloseRequested: FinnComp.closeWindow(windowId)
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: Math.max(1, Math.round(outputWindow.uiScale))
                    color: FinnTheme.hairSoft
                }
            }

            FinnContextMenu {
                id: ssdTitleMenu
                z: 30
                scaleFactor: outputWindow.uiScale
                onTriggered: function(itemId) {
                    if (itemId === "minimize") FinnComp.minimizeWindow(windowId)
                    else if (itemId === "maximize") FinnComp.toggleMaximize(windowId)
                    else if (itemId === "close") FinnComp.closeWindow(windowId)
                }
            }

            // RoundedClip enforces the exact Start Menu / Taskbar superellipse corner radius
            // (outputWindow.appWindowRadius) on all app windows uniformly.
            RoundedClip {
                anchors.fill: parent
                radius: (!fullscreen && !maximized && zIndex < 4000 &&
                         (serverDecorated || !winDelegate.hasCsdShadowMargin))
                    ? outputWindow.appWindowRadius : 0

                // Live Wayland client surface buffer rendered directly via WaylandQuickItem
                WaylandQuickItem {
                    id: surfaceItem
                    readonly property real availH: winDelegate.height -
                        ((serverDecorated && !fullscreen) ? (outputWindow.ssdBarHeight - topCropPx) : 0)
                    anchors.top: parent.top
                    anchors.topMargin: (serverDecorated && !fullscreen)
                        ? (outputWindow.ssdBarHeight - topCropPx) : 0
                    anchors.left: parent.left
                    surface: surfaceObject ? surfaceObject.surface : null
                    inputEventsEnabled: true
                    touchEventsEnabled: true
                    focusOnClick: true
                    focus: focused
                    onSurfaceDestroyed: FinnComp.closeWindow(windowId)
                    onSurfaceChanged: {
                        if (focused && surface) {
                            Qt.callLater(function() {
                                surfaceItem.forceActiveFocus()
                                surfaceItem.takeFocus()
                            })
                        }
                    }

                    transform: Scale {
                        origin.x: 0
                        origin.y: 0
                        xScale: (surfaceItem.width > 16 &&
                                 Math.abs(winDelegate.width - surfaceItem.width) > 0.5)
                            ? (winDelegate.width / surfaceItem.width) : 1.0
                        yScale: (surfaceItem.height > 16 &&
                                 Math.abs(surfaceItem.availH - surfaceItem.height) > 0.5)
                            ? (surfaceItem.availH / surfaceItem.height) : 1.0
                    }
                }
            }

            // Software-renderer fallback corner mask: applies the exact Start Menu /
            // Taskbar superellipse corner radius to every non-fullscreen app window
            // (including GTK4 CSD windows inside their xdgGeom bounds).
            CompositorBackdrop {
                visible: FinnComp.softwareRenderer && !fullscreen && !maximized && zIndex < 4000
                x: (!serverDecorated && winDelegate.hasCsdShadowMargin) ? winDelegate.xdgGeom.x : 0
                y: (!serverDecorated && winDelegate.hasCsdShadowMargin) ? winDelegate.xdgGeom.y : 0
                width: (!serverDecorated && winDelegate.hasCsdShadowMargin) ? winDelegate.xdgGeom.width : parent.width
                height: (!serverDecorated && winDelegate.hasCsdShadowMargin) ? winDelegate.xdgGeom.height : parent.height
                z: 5
                server: FinnComp
                windowId: model.windowId
                screenX: winDelegate.x + x
                screenY: winDelegate.y + y
                radius: outputWindow.appWindowRadius
                cornerMaskOnly: true
                backdropVersion: FinnComp.backdropVersion
            }

            // Crisp hairline border overlay on top of clipped SSD surface so all 4
            // rounded corners share the exact FinnApplicationWindow rim.
            FinnSquircle {
                visible: serverDecorated && !fullscreen && !maximized
                anchors.fill: parent
                z: 6
                radius: outputWindow.appWindowRadius
                color: "transparent"
                borderColor: focused
                    ? (FinnTheme.dark ? "#24FFFFFF" : "#18000000")
                    : FinnTheme.hairSoft
                borderWidth: 0.75 * outputWindow.uiScale
                specularRim: focused
                shadow: false
            }

            // Floating FinnOS controls for client-decorated windows that
            // negotiated xdg-decoration (Chromium/Electron/GTK4): their
            // own frames often draw only a close button, so offer the
            // standard [maximize][minimize][close] pill at the top-right
            // corner. FinnUI apps never negotiate xdg-decoration and SSD
            // windows already have the pill in their titlebar.
            Item {
                visible: csdNegotiated && !serverDecorated && !fullscreen
                anchors.top: parent.top
                anchors.right: parent.right
                // Align to the client's window geometry (not the buffer
                // corner) so shadow-margin insets don't float the pill
                // over the desktop.
                anchors.topMargin: Math.max(6, Math.round(6 * outputWindow.uiScale))
                    + (winDelegate.hasCsdShadowMargin ? winDelegate.xdgGeom.y : 0)
                anchors.rightMargin: Math.max(6, Math.round(6 * outputWindow.uiScale))
                    + (winDelegate.hasCsdShadowMargin
                        ? Math.max(0, parent.width - (winDelegate.xdgGeom.x + winDelegate.xdgGeom.width))
                        : 0)
                width: Math.round(88 * outputWindow.uiScale)
                height: Math.round(28 * outputWindow.uiScale)
                z: 8
                opacity: focused ? 1.0 : 0.74

                FinnWindowControls {
                    anchors.centerIn: parent
                    scale: outputWindow.uiScale
                    maximized: model.maximized || model.fullscreen
                    onMinimizeRequested: FinnComp.minimizeWindow(windowId)
                    onMaximizeRequested: FinnComp.toggleMaximize(windowId)
                    onCloseRequested: FinnComp.closeWindow(windowId)
                }
            }

            property bool _wasFocused: false
            readonly property bool _isFocused: focused
            on_IsFocusedChanged: {
                if (_isFocused && !_wasFocused) {
                    Qt.callLater(function() {
                        if (surfaceItem.surface) {
                            surfaceItem.forceActiveFocus()
                            surfaceItem.takeFocus()
                        }
                    })
                }
                _wasFocused = _isFocused
            }
            Component.onCompleted: {
                _wasFocused = _isFocused
                if (_isFocused && surfaceItem.surface) {
                    Qt.callLater(function() {
                        surfaceItem.forceActiveFocus()
                        surfaceItem.takeFocus()
                    })
                }
            }

            MouseArea {
                anchors.fill: parent
                z: -1
                enabled: !fullscreen
                propagateComposedEvents: true
                onPressed: (mouse) => {
                    if (FinnComp.overviewActive) FinnComp.toggleOverview()
                    FinnComp.focusWindow(windowId)
                    surfaceItem.forceActiveFocus()
                    surfaceItem.takeFocus()
                    mouse.accepted = false
                }
            }
        }
    }

    // Active xdg_popup surfaces (menus, dropdowns, URL bar completions for Firefox/GTK/Qt)
    Repeater {
        parent: zoomedScene
        model: FinnComp.activePopups
        delegate: WaylandQuickItem {
            x: modelData.x
            y: modelData.y
            z: 6000 + index
            surface: modelData.surface
            inputEventsEnabled: true
            touchEventsEnabled: true
            focusOnClick: true
        }
    }

    // Real-time behind-taskbar & behind-popover backdrop blur (blurs wallpaper + all windows beneath!).
    // Fixed item pool avoids tearing down and recreating QQuickPaintedItem textures
    // on every frame while the taskbar animates between floating and docked modes.
    Repeater {
        parent: zoomedScene
        model: 12
        delegate: CompositorBackdrop {
            readonly property var rectData: (index < FinnComp.overlayBlurRects.length)
                ? FinnComp.overlayBlurRects[index] : null
            visible: rectData !== null && width > 0 && height > 0
            x: rectData ? rectData.x : 0
            y: rectData ? rectData.y : 0
            width: rectData ? rectData.w : 0
            height: rectData ? rectData.h : 0
            z: 4999
            server: FinnComp
            windowId: 0
            screenX: x
            screenY: y
            radius: rectData ? rectData.r : 0
            backdropVersion: visible ? FinnComp.backdropVersion : 0
        }
    }

    // Topmost compositor-rendered Figma morphing pointer (above SessionLock at 7000)
    CompositorCursor {
        visible: FinnComp.cursorVisible
        x: Math.round(FinnComp.cursorX - FinnComp.cursorHotspotX)
        y: Math.round(FinnComp.cursorY - FinnComp.cursorHotspotY)
        width: FinnComp.cursorSize
        height: FinnComp.cursorSize
        z: 9000
        server: FinnComp
        darkTheme: FinnComp.darkTheme
        cursorVersion: FinnComp.cursorVersion
    }
}
