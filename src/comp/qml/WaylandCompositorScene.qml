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
    readonly property int ssdBarHeight: FinnComp.titlebarHeight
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
            x: winX
            y: winY
            // Transform the existing painted layers together. Resizing each painted
            // texture per frame competes with the client repaint on high-DPI outputs.
            readonly property bool inFlight: layoutBase.width > 0 && layoutBase.height > 0
            width: inFlight ? layoutBase.width : winWidth
            height: inFlight ? layoutBase.height : winHeight
            transform: Scale {
                xScale: winDelegate.inFlight ? winWidth / winDelegate.width : 1
                yScale: winDelegate.inFlight ? winHeight / winDelegate.height : 1
            }
            z: zIndex
            opacity: winOpacity
            scale: winScale
            transformOrigin: Item.Center

            readonly property rect xdgGeomRaw: xdgWindowGeometry
            readonly property bool floating: !fullscreen && !maximized
            property real frameRadius: floating ? outputWindow.appWindowRadius : 0
            Behavior on frameRadius {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 290; easing.type: Easing.InOutCubic }
            }
            property real chromeFraction: serverDecorated && !fullscreen ? 1 : 0
            Behavior on chromeFraction {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.InOutCubic }
            }
            // The surface transform below already removes the client's shadow
            // margins. Project only remaining transparent insets into frame space.
            CompositorBackdrop {
                enabled: false
                visible: !fullscreen && (wantsBackdropBlur || serverDecorated)
                readonly property rect geom: winDelegate.xdgGeomRaw
                readonly property real rightPad: surfaceItem.hasGeom
                    ? Math.max(0, surfaceItem.width - geom.x - geom.width) : 0
                readonly property real bottomPad: surfaceItem.hasGeom
                    ? Math.max(0, surfaceItem.height - geom.y - geom.height) : 0
                x: serverDecorated ? 0 : Math.max(0, backdropInsetLeft - (surfaceItem.hasGeom ? geom.x : 0)) * surfaceItem.geoScaleX
                y: serverDecorated ? 0 : Math.max(0, backdropInsetTop - (surfaceItem.hasGeom ? geom.y : 0)) * surfaceItem.geoScaleY
                width: serverDecorated ? parent.width
                    : Math.max(0, parent.width - x - Math.max(0, backdropInsetRight - rightPad) * surfaceItem.geoScaleX)
                height: serverDecorated ? parent.height
                    : Math.max(0, parent.height - y - Math.max(0, backdropInsetBottom - bottomPad) * surfaceItem.geoScaleY)
                z: -2
                server: FinnComp
                windowId: model.windowId
                screenX: (winDelegate.inFlight ? layoutBase.x : winDelegate.x) + x
                screenY: (winDelegate.inFlight ? layoutBase.y : winDelegate.y) + y
                radius: winDelegate.inFlight || winDelegate.floating ? Math.max(outputWindow.appWindowRadius, serverDecorated ? 0 : backdropRadius) : 0
                backdropVersion: FinnComp.backdropVersion
            }

            // Soft Sequoia-grade elevation shadow behind windows. The 14px shadow
            // padding is cancelled by a -14px margin so the cutout body matches the
            // window rect exactly; otherwise the halo sits detached from the edge.
            FinnSquircle {
                visible: opacity > 0.001
                opacity: winDelegate.frameRadius / Math.max(1, outputWindow.appWindowRadius)
                anchors.fill: parent
                anchors.margins: -14
                z: -3
                radius: outputWindow.appWindowRadius
                color: "transparent"
                borderWidth: 0
                specularRim: false
                shadow: true
                shadowPadding: 14
                shadowAlpha: focused ? (FinnTheme.dark ? 58 : 34) : (FinnTheme.dark ? 24 : 14)
            }

            // A second opaque fill under the title bar would hide the live blur.
            Item {
                visible: opacity > 0
                enabled: serverDecorated && !fullscreen
                opacity: winDelegate.chromeFraction
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                height: outputWindow.ssdBarHeight
                z: 4

                FinnSquircle {
                    anchors.fill: parent
                    topLeftRadius: winDelegate.frameRadius
                    topRightRadius: winDelegate.frameRadius
                    bottomLeftRadius: 0
                    bottomRightRadius: 0
                    color: FinnTheme.withAlpha(FinnTheme.bone, focused ? 0.72 : 0.80)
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
                                { id: "snap-left", label: qsTranslate("FinnOS", "Snap left") },
                                { id: "snap-right", label: qsTranslate("FinnOS", "Snap right") },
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
                    anchors.rightMargin: Math.round(10 * outputWindow.uiScale)
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(ssdControls.implicitWidth * outputWindow.uiScale)
                    height: Math.round(ssdControls.implicitHeight * outputWindow.uiScale)
                    opacity: focused ? 1.0 : 0.74

                    FinnWindowControls {
                        id: ssdControls
                        anchors.centerIn: parent
                        scale: outputWindow.uiScale
                        maximized: model.maximized || model.fullscreen
                        onMinimizeRequested: FinnComp.minimizeWindow(windowId)
                        onMaximizeRequested: FinnComp.toggleMaximize(windowId)
                        onSnapLayoutRequested: function(preset) { FinnComp.applySnapLayout(windowId, preset) }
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
                    else if (itemId === "snap-left") FinnComp.applySnapLayout(windowId, 0)
                    else if (itemId === "snap-right") FinnComp.applySnapLayout(windowId, 1)
                    else if (itemId === "close") FinnComp.closeWindow(windowId)
                }
            }

            // RoundedClip enforces the exact Start Menu / Taskbar superellipse corner radius
            // (outputWindow.appWindowRadius) on all app windows uniformly.
            RoundedClip {
                anchors.fill: parent
                radius: winDelegate.frameRadius

                // Live Wayland client surface buffer rendered directly via WaylandQuickItem
                ClientSurfaceItem {
                    id: surfaceItem
                    readonly property real topMargin: outputWindow.ssdBarHeight * winDelegate.chromeFraction
                    readonly property real availH: winDelegate.height - topMargin
                    // Align the surface by its xdg window geometry (not the
                    // buffer corner) via item offset + Scale transform:
                    // clients with shadow-margin insets (Chromium/GDK)
                    // then fill the window exactly with no clipping or
                    // empty border, and pointer/resize hit areas line up
                    // with the drawn content. Window geometry is already
                    // in destination coordinates (see xdgGeom above).
                    readonly property bool hasGeom: winDelegate.xdgGeomRaw.width > 16
                        && winDelegate.xdgGeomRaw.height > 16
                        && winDelegate.xdgGeomRaw.x + winDelegate.xdgGeomRaw.width <= width + 1
                        && winDelegate.xdgGeomRaw.y + winDelegate.xdgGeomRaw.height <= height + 1
                    readonly property real geoDestW: hasGeom ? winDelegate.xdgGeomRaw.width : 0
                    readonly property real geoDestH: hasGeom ? winDelegate.xdgGeomRaw.height : 0
                    readonly property real geoScaleX: (hasGeom && geoDestW > 0)
                        ? winDelegate.width / geoDestW : 1.0
                    readonly property real geoScaleY: (hasGeom && geoDestH > 0)
                        ? availH / geoDestH : 1.0
                    x: hasGeom ? -winDelegate.xdgGeomRaw.x * geoScaleX : 0
                    y: topMargin - (hasGeom ? winDelegate.xdgGeomRaw.y * geoScaleY : 0)
                    surface: surfaceObject
                    inputEventsEnabled: true
                    touchEventsEnabled: true
                    focusOnClick: true
                    // Transfer focus after the delegate is complete. A live focus
                    // binding here competes with forceActiveFocus during creation.
                    onSurfaceChanged: if (focused && surface) Qt.callLater(winDelegate.takeFocusIfCurrent)

                    transform: Scale {
                        origin.x: 0
                        origin.y: 0
                        xScale: surfaceItem.hasGeom ? surfaceItem.geoScaleX
                            : ((surfaceItem.width > 16 &&
                                Math.abs(winDelegate.width - surfaceItem.width) > 0.5)
                                ? (winDelegate.width / surfaceItem.width) : 1.0)
                        yScale: surfaceItem.hasGeom ? surfaceItem.geoScaleY
                            : ((surfaceItem.height > 16 &&
                                Math.abs(surfaceItem.availH - surfaceItem.height) > 0.5)
                                ? (surfaceItem.availH / surfaceItem.height) : 1.0)
                    }
                }
            }

            // The clip node does not enclose every Wayland child node.
            // Cover only the four outside corners in final frame coordinates.
            CompositorBackdrop {
                enabled: false
                visible: opacity > 0.001
                opacity: winDelegate.frameRadius / Math.max(1, outputWindow.appWindowRadius)
                anchors.fill: parent
                z: 5
                server: FinnComp
                windowId: model.windowId
                screenX: (winDelegate.inFlight ? layoutBase.x : winDelegate.x) + x
                screenY: (winDelegate.inFlight ? layoutBase.y : winDelegate.y) + y
                radius: outputWindow.appWindowRadius
                cornerMaskOnly: true
                backdropVersion: FinnComp.backdropVersion
            }

            // Crisp hairline border overlay on the clipped surface so all 4
            // rounded corners share the exact FinnApplicationWindow rim.
            // enabled:false for the same wheel-delivery reason as the mask above.
            FinnSquircle {
                enabled: false
                visible: opacity > 0.001
                opacity: winDelegate.frameRadius / Math.max(1, outputWindow.appWindowRadius)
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

            function takeFocusIfCurrent() {
                if (!surfaceItem || !surfaceItem.surface || !focused || !visible) return
                if (surfaceItem.surface.isDestroyed()) return
                surfaceItem.forceActiveFocus()
                surfaceItem.takeFocus()
            }
            onVisibleChanged: if (visible && _isFocused) Qt.callLater(takeFocusIfCurrent)
            readonly property bool _isFocused: focused
            on_IsFocusedChanged: if (_isFocused) Qt.callLater(takeFocusIfCurrent)
            Component.onCompleted: if (_isFocused) Qt.callLater(takeFocusIfCurrent)

            MouseArea {
                anchors.fill: parent
                z: -1
                enabled: !fullscreen
                propagateComposedEvents: true
                onPressed: (mouse) => {
                    if (FinnComp.overviewActive) FinnComp.toggleOverview()
                    FinnComp.focusWindow(windowId)
                    winDelegate.takeFocusIfCurrent()
                    mouse.accepted = false
                }
            }
        }
    }

    // Active xdg_popup surfaces (menus, dropdowns, URL bar completions for Firefox/GTK/Qt)
    Repeater {
        parent: zoomedScene
        model: FinnComp.activePopups
        delegate: ClientSurfaceItem {
            x: modelData.x
            y: modelData.y
            z: modelData.z
            transform: Scale {
                origin.x: 0
                origin.y: 0
                xScale: modelData.scaleX
                yScale: modelData.scaleY
            }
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
            opacity: rectData ? rectData.opacity : 0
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

    // Drag-to-edge snap preview ghost. The compositor only notifies on
    // zone changes, so this rectangle repaints a handful of times per
    // drag; the Behaviors just ease it between zones.
    FinnSquircle {
        parent: zoomedScene
        z: 4600
        visible: FinnComp.snapPreviewActive || opacity > 0.01
        opacity: FinnComp.snapPreviewActive ? 1.0 : 0.0
        x: FinnComp.snapPreviewX
        y: FinnComp.snapPreviewY
        width: FinnComp.snapPreviewWidth
        height: FinnComp.snapPreviewHeight
        radius: FinnComp.snapPreviewZone === 1 ? 0 : outputWindow.appWindowRadius
        color: FinnTheme.withAlpha(FinnTheme.accent, 0.16)
        borderColor: FinnTheme.accent
        borderWidth: 1.5 * outputWindow.uiScale
        specularRim: false
        shadow: false

        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
        }
        Behavior on x {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }
        Behavior on y {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }
        Behavior on width {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }
        Behavior on height {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }
    }

    // Split-screen picker: after a snap, the still-open side of the
    // layout offers the other windows on this desktop. The dim layer
    // dismisses on any press outside the panel; candidates come from the
    // same window model as the scene (no extra polling), and their live
    // surfaces are drawn cover-fitted and input-disabled.
    Rectangle {
        parent: zoomedScene
        anchors.fill: parent
        z: 6490
        visible: FinnComp.snapAssistActive
        color: "#090B10"
        opacity: 0.30

        MouseArea {
            anchors.fill: parent
            onPressed: FinnComp.cancelSnapAssist()
        }
    }

    Item {
        id: assistPanel
        parent: zoomedScene
        z: 6500
        visible: FinnComp.snapAssistActive || opacity > 0.01
        opacity: FinnComp.snapAssistActive ? 1.0 : 0.0

        readonly property real inset: Math.round(12 * outputWindow.uiScale)
        x: FinnComp.snapAssistX + inset
        y: FinnComp.snapAssistY + inset
        width: Math.max(180 * outputWindow.uiScale, FinnComp.snapAssistWidth - inset * 2)
        height: Math.min(
            Math.max(120 * outputWindow.uiScale, assistCol.implicitHeight + inset * 2),
            Math.max(120 * outputWindow.uiScale, FinnComp.snapAssistHeight - inset * 2))

        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }

        FinnSquircle {
            anchors.fill: parent
            radius: outputWindow.appWindowRadius
            color: FinnTheme.withAlpha(FinnTheme.bone, 0.96)
            borderColor: FinnTheme.hair
            borderWidth: 0.75 * outputWindow.uiScale
            specularRim: true
            shadow: true
            shadowAlpha: FinnTheme.dark ? 44 : 22
        }

        Column {
            id: assistCol
            anchors.fill: parent
            anchors.margins: assistPanel.inset
            spacing: Math.round(8 * outputWindow.uiScale)

            Item {
                width: parent.width
                height: Math.round(24 * outputWindow.uiScale)

                Row {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Math.round(8 * outputWindow.uiScale)

                    Text {
                        text: qsTranslate("FinnOS", "Split screen")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: Math.round(14 * outputWindow.uiScale)
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Step %1 of %2")
                            .arg(FinnComp.snapAssistSlotIndex)
                            .arg(FinnComp.snapAssistSlotCount)
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: Math.round(12 * outputWindow.uiScale)
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                FinnIconButton {
                    iconName: "x"
                    buttonSize: Math.round(24 * outputWindow.uiScale)
                    iconSize: Math.round(14 * outputWindow.uiScale)
                    radius: FinnTheme.radiusXs
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    onClicked: FinnComp.cancelSnapAssist()
                }
            }

            Text {
                visible: FinnComp.snapAssistCandidateCount === 0
                width: parent.width
                wrapMode: Text.WordWrap
                text: qsTranslate("FinnOS",
                    "No other windows on this desktop yet. Open another window and snap again, or close this picker.")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: Math.round(12 * outputWindow.uiScale)
            }

            Flickable {
                id: assistFlick
                visible: FinnComp.snapAssistCandidateCount > 0
                width: parent.width
                height: Math.min(assistFlow.implicitHeight,
                    Math.max(90 * outputWindow.uiScale,
                             FinnComp.snapAssistHeight - 90 * outputWindow.uiScale))
                contentWidth: width
                contentHeight: assistFlow.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Flow {
                    id: assistFlow
                    width: assistFlick.width
                    spacing: Math.round(10 * outputWindow.uiScale)

                    Repeater {
                        // A hidden WaylandQuickItem still attaches to every subsurface.
                        model: FinnComp.snapAssistActive ? FinnCompWindows : null
                        delegate: Item {
                            id: assistTile
                            visible: FinnComp.snapAssistActive
                                && windowId !== FinnComp.snapAssistAnchorId
                                && !minimized && !fullscreen
                                && (desktopIndex < 0 || desktopIndex === FinnComp.currentDesktop)
                                && FinnComp.snapAssistPlacedIds.indexOf(windowId) < 0
                            width: Math.round(176 * outputWindow.uiScale)
                            height: Math.round(132 * outputWindow.uiScale)

                            FinnSquircle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusMd
                                color: FinnTheme.tile
                                borderColor: assistTileMa.containsMouse ? FinnTheme.accent : FinnTheme.hairSoft
                                borderWidth: assistTileMa.containsMouse ? 1.5 : 0.75
                                specularRim: false
                                shadow: false
                            }

                            Column {
                                anchors.fill: parent
                                anchors.margins: Math.round(8 * outputWindow.uiScale)
                                spacing: Math.round(6 * outputWindow.uiScale)

                                Item {
                                    id: thumbArea
                                    width: parent.width
                                    height: Math.round(88 * outputWindow.uiScale)
                                    clip: true

                                    readonly property real natW: (surfaceObject && surfaceObject.destinationSize.width > 0)
                                        ? surfaceObject.destinationSize.width
                                        : (surfaceObject ? surfaceObject.bufferSize.width : 0)
                                    readonly property real natH: (surfaceObject && surfaceObject.destinationSize.height > 0)
                                        ? surfaceObject.destinationSize.height
                                        : (surfaceObject ? surfaceObject.bufferSize.height : 0)
                                    readonly property real coverScale: natW > 0 && natH > 0
                                        ? Math.max(width / natW, height / natH) : 1

                                    Rectangle {
                                        anchors.fill: parent
                                        visible: thumbArea.natW <= 0
                                        color: FinnTheme.surfaceHover
                                        Text {
                                            anchors.centerIn: parent
                                            text: title.length > 0 ? title.charAt(0) : "?"
                                            color: FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: Math.round(22 * outputWindow.uiScale)
                                            font.weight: Font.Medium
                                        }
                                    }

                                    WaylandQuickItem {
                                        visible: thumbArea.natW > 0
                                        x: (thumbArea.width - thumbArea.natW * thumbArea.coverScale) / 2
                                        y: (thumbArea.height - thumbArea.natH * thumbArea.coverScale) / 2
                                        width: thumbArea.natW > 0 ? thumbArea.natW : thumbArea.width
                                        height: thumbArea.natH > 0 ? thumbArea.natH : thumbArea.height
                                        surface: assistTile.visible ? surfaceObject : null
                                        inputEventsEnabled: false
                                        touchEventsEnabled: false
                                        transform: Scale {
                                            origin.x: 0
                                            origin.y: 0
                                            xScale: thumbArea.coverScale
                                            yScale: thumbArea.coverScale
                                        }
                                    }
                                }

                                Text {
                                    width: parent.width
                                    text: title
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: Math.round(12 * outputWindow.uiScale)
                                    elide: Text.ElideRight
                                }
                            }

                            MouseArea {
                                id: assistTileMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: FinnComp.pickSnapAssistWindow(windowId)
                            }
                        }
                    }
                }
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        z: 8999
        enabled: false
        visible: FinnComp.eyeCare
        color: FinnTheme.eyeTint
    }

    // Topmost compositor-rendered Figma morphing pointer (above SessionLock at 7000).
    // enabled:false is load-bearing: the cursor always sits exactly at the
    // pointer position, so as the topmost item it would otherwise swallow
    // every wheel event (ignored wheel events propagate to the parent, never
    // to the window surface below).
    CompositorCursor {
        enabled: false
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
