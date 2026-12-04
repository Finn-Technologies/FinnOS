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
        color: FinnComp.darkTheme && FinnTheme.dimWallpaperInDarkMode
            ? FinnTheme.withAlpha("#090B10", 0.62) : "transparent"
        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionTheme }
        }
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
