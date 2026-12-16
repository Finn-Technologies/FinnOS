import QtQuick
import QtQuick.Window
import FinnUI 1.0
import FinnComp 1.0

// GPU-accelerated Qt Quick Scene Graph for finn-comp.
// Maintains the strict 8-layer Plasma/FinnOS stacking order:
//   0: Background
//   1000: LayerBackground (wallpaper)
//   2000: LayerBottom
//   3000: Toplevels (spring-animated XDG & Xwayland surfaces + optional FinnOS SSD)
//   4000: LayerTop (dock / status bars)
//   5000: Fullscreen
//   6000: LayerOverlay (popovers / spotlight / notifications)
//   7000: SessionLock
Window {
    id: outputWindow
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 1280
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 832
    visible: true
    color: FinnComp.darkTheme ? "#0B0E14" : "#E8EEF7"
    title: "FinnOS Compositor"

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

    // Overview subtle backdrop dim when KWin-style Present Windows is active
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

    // Layer 3000 & 5000: Managed Toplevels & Fullscreen Surfaces
    Repeater {
        parent: zoomedScene
        model: FinnCompWindows
        delegate: Item {
            id: winDelegate
            visible: winOpacity > 0.01 && (desktopIndex < 0 || desktopIndex === FinnComp.currentDesktop)
            x: winX
            y: winY
            width: winWidth
            height: winHeight
            z: zIndex
            opacity: winOpacity
            scale: winScale
            transformOrigin: Item.Center

            // Lightweight FinnOS SSD frame (only for clients requesting server decorations)
            FinnSquircle {
                anchors.fill: parent
                radius: fullscreen || maximized ? 0 : FinnTheme.radiusLg
                color: FinnTheme.bone
                borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                borderWidth: focused ? 1.5 : 1.0
                specularRim: !fullscreen && !maximized
                shadow: !fullscreen && !maximized
                shadowAlpha: focused ? 26 : 14
            }

            // SSD Header band when serverDecorated is true (or preview mode)
            Item {
                visible: serverDecorated && !fullscreen
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                height: 36

                MouseArea {
                    anchors.fill: parent
                    onPressed: FinnComp.startWindowMove(windowId)
                    onDoubleClicked: FinnComp.toggleMaximize(windowId)
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 14
                    anchors.verticalCenter: parent.verticalCenter
                    text: title
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    elide: Text.ElideRight
                }

                FinnWindowControls {
                    anchors.right: parent.right
                    anchors.rightMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    maximized: model.maximized || model.fullscreen
                    onMinimizeRequested: FinnComp.minimizeWindow(windowId)
                    onMaximizeRequested: FinnComp.toggleMaximize(windowId)
                    onSnapLayoutRequested: function(preset) { FinnComp.applySnapLayout(windowId, preset) }
                    onCloseRequested: FinnComp.closeWindow(windowId)
                }

                FinnDivider {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                }
            }

            // Click anywhere on window to focus (or exit Overview and activate)
            MouseArea {
                anchors.fill: parent
                z: -1
                onPressed: {
                    if (FinnComp.overviewActive) {
                        FinnComp.toggleOverview()
                    }
                    FinnComp.focusWindow(windowId)
                }
            }
        }
    }

    // Drag-to-edge snap preview ghost (see WaylandCompositorScene.qml).
    FinnSquircle {
        parent: zoomedScene
        z: 4600
        visible: FinnComp.snapPreviewActive || opacity > 0.01
        opacity: FinnComp.snapPreviewActive ? 1.0 : 0.0
        x: FinnComp.snapPreviewX
        y: FinnComp.snapPreviewY
        width: FinnComp.snapPreviewWidth
        height: FinnComp.snapPreviewHeight
        radius: FinnComp.snapPreviewZone === 1 ? 0 : FinnTheme.radiusLg
        color: FinnTheme.withAlpha(FinnTheme.accent, 0.16)
        borderColor: FinnTheme.accent
        borderWidth: 1.5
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

    // Split-screen picker (preview tiles carry titles; there are no live
    // client surfaces in the harness). Mirrors WaylandCompositorScene.qml.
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

        readonly property real inset: 12
        x: FinnComp.snapAssistX + inset
        y: FinnComp.snapAssistY + inset
        width: Math.max(180, FinnComp.snapAssistWidth - inset * 2)
        height: Math.min(
            Math.max(120, assistCol.implicitHeight + inset * 2),
            Math.max(120, FinnComp.snapAssistHeight - inset * 2))

        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }

        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusLg
            color: FinnTheme.withAlpha(FinnTheme.bone, 0.96)
            borderColor: FinnTheme.hair
            borderWidth: 0.75
            specularRim: true
            shadow: true
            shadowAlpha: FinnTheme.dark ? 44 : 22
        }

        Column {
            id: assistCol
            anchors.fill: parent
            anchors.margins: assistPanel.inset
            spacing: 8

            Item {
                width: parent.width
                height: 24

                Row {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    Text {
                        text: qsTranslate("FinnOS", "Split screen")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Step %1 of %2")
                            .arg(FinnComp.snapAssistSlotIndex)
                            .arg(FinnComp.snapAssistSlotCount)
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                FinnIconButton {
                    iconName: "x"
                    buttonSize: 24
                    iconSize: 14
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
                font.pixelSize: 12
            }

            Flickable {
                id: assistFlick
                visible: FinnComp.snapAssistCandidateCount > 0
                width: parent.width
                height: Math.min(assistFlow.implicitHeight,
                    Math.max(90, FinnComp.snapAssistHeight - 90))
                contentWidth: width
                contentHeight: assistFlow.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Flow {
                    id: assistFlow
                    width: assistFlick.width
                    spacing: 10

                    Repeater {
                        model: FinnCompWindows
                        delegate: Item {
                            id: assistTile
                            visible: FinnComp.snapAssistActive
                                && windowId !== FinnComp.snapAssistAnchorId
                                && !minimized && !fullscreen
                                && (desktopIndex < 0 || desktopIndex === FinnComp.currentDesktop)
                                && FinnComp.snapAssistPlacedIds.indexOf(windowId) < 0
                            width: 176
                            height: 132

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
                                anchors.margins: 8
                                spacing: 6

                                FinnSquircle {
                                    width: parent.width
                                    height: 88
                                    radius: FinnTheme.radiusSm
                                    color: FinnTheme.surfaceHover
                                    borderWidth: 0
                                    specularRim: false
                                    shadow: false

                                    Text {
                                        anchors.centerIn: parent
                                        text: title.length > 0 ? title.charAt(0) : "?"
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 26
                                        font.weight: Font.Medium
                                    }
                                }

                                Text {
                                    width: parent.width
                                    text: title
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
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

    // Virtual desktop indicator pill (shown cleanly in Overview)
    FinnGlassPanel {
        parent: zoomedScene
        visible: FinnComp.overviewActive && FinnComp.desktopCount > 1
        anchors.top: parent.top
        anchors.topMargin: 20
        anchors.horizontalCenter: parent.horizontalCenter
        width: desktopRow.implicitWidth + 32
        height: 40
        radius: FinnTheme.radiusPill
        z: 6100

        Row {
            id: desktopRow
            anchors.centerIn: parent
            spacing: 8
            Repeater {
                model: FinnComp.desktopCount
                delegate: FinnButton {
                    text: "Desktop " + (index + 1)
                    variant: index === FinnComp.currentDesktop ? "primary" : "ghost"
                    implicitHeight: 28
                    onClicked: FinnComp.switchDesktop(index)
                }
            }
        }
    }

    // Preview pointer-morph showcase bar (hover any chip to watch smooth Figma pointer morphs)
    FinnGlassPanel {
        parent: zoomedScene
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 16
        anchors.horizontalCenter: parent.horizontalCenter
        width: pointerRow.implicitWidth + 24
        height: 40
        radius: FinnTheme.radiusPill
        z: 6200

        Row {
            id: pointerRow
            anchors.centerIn: parent
            spacing: 6
            Repeater {
                model: [
                    "default", "pointer", "loading", "text", "cross",
                    "zoom-in", "zoom-out", "resize-ew", "resize-ns",
                    "resize-nwse", "resize-nesw", "move", "forbidden"
                ]
                delegate: Rectangle {
                    readonly property bool active: FinnComp.cursorShapeName === modelData
                    width: lbl.implicitWidth + 14
                    height: 26
                    radius: 13
                    color: active ? FinnTheme.accent : "transparent"
                    Text {
                        id: lbl
                        anchors.centerIn: parent
                        text: modelData
                        color: active ? "#FFFFFF" : FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                    }
                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: FinnComp.setCursorShape(modelData)
                        onClicked: FinnComp.setCursorShape(modelData)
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
    // enabled:false: purely visual; must never intercept wheel/input events.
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
