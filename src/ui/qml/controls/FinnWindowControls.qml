import QtQuick
import FinnUI 1.0

// Exact Figma Settings App / Window Options (20:106: 88x28, r=6, 0.5px hair_soft)
// plus the Windows-style snap-layout popup: resting the pointer on the
// maximize button for a beat opens six layout tiles; clicking one asks the
// host to snap this window there (the compositor then offers the remaining
// slots in its split-screen picker). A plain click still toggles maximize
// immediately, exactly as before. Hosts wire snapLayoutRequested(preset);
// preset indices match SnapLayoutPreset in src/comp/core/snap_layout.hpp.
Item {
    id: root
    property bool maximized: false
    property bool snapLayoutsEnabled: true
    property bool snapLayoutPopupOpen: false

    signal maximizeRequested()
    signal minimizeRequested()
    signal closeRequested()
    signal snapLayoutRequested(int preset)

    implicitWidth: 88
    implicitHeight: 28
    width: 88
    height: 28

    property bool maximizeHovered: false
    property bool popupHovered: false

    function refreshSnapPopupClose() {
        if (!snapLayoutsEnabled || (!maximizeHovered && !popupHovered)) {
            snapCloseTimer.start()
        } else {
            snapCloseTimer.stop()
        }
    }

    function closeSnapPopup() {
        snapHoverTimer.stop()
        snapCloseTimer.stop()
        snapLayoutPopupOpen = false
    }

    // One-shot timers created once with the controls: nothing polls, and
    // the popup subtree only renders while it is open.
    Timer {
        id: snapHoverTimer
        interval: 650
        repeat: false
        onTriggered: if (root.snapLayoutsEnabled) root.snapLayoutPopupOpen = true
    }

    Timer {
        id: snapCloseTimer
        interval: 300
        repeat: false
        onTriggered: root.snapLayoutPopupOpen = false
    }

    // Quiet floating window controls pill
    FinnSquircle {
        anchors.fill: parent
        radius: FinnTheme.radiusMd
        color: FinnTheme.dark
            ? FinnTheme.withAlpha("#FFFFFF", 0.06)
            : FinnTheme.withAlpha("#0F141A", 0.04)
        borderColor: FinnTheme.dark
            ? FinnTheme.withAlpha("#FFFFFF", 0.08)
            : FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false
    }

    Row {
        anchors.centerIn: parent
        spacing: 8

        FinnIconButton {
            iconName: root.maximized ? "collapse" : "expand"
            buttonSize: 20
            iconSize: 13
            iconColor: FinnTheme.dim
            radius: FinnTheme.radiusXs
            activeFocusOnTab: false
            onHoverChanged: function(hovered) {
                root.maximizeHovered = hovered
                if (hovered && root.snapLayoutsEnabled && !root.snapLayoutPopupOpen) {
                    snapHoverTimer.restart()
                } else {
                    snapHoverTimer.stop()
                }
                root.refreshSnapPopupClose()
            }
            onClicked: {
                root.closeSnapPopup()
                root.maximizeRequested()
            }
        }

        FinnIconButton {
            iconName: "minimise"
            buttonSize: 20
            iconSize: 13
            iconColor: FinnTheme.dim
            radius: FinnTheme.radiusXs
            activeFocusOnTab: false
            onClicked: root.minimizeRequested()
        }

        FinnIconButton {
            iconName: "x"
            buttonSize: 20
            iconSize: 12
            iconColor: FinnTheme.dim
            radius: FinnTheme.radiusXs
            dangerHover: true
            activeFocusOnTab: false
            onClicked: root.closeRequested()
        }
    }

    // Snap-layout popup, right-aligned under the controls pill. It is a
    // child of the pill, so it inherits the host's scale (compositor UI
    // scale in finn-comp scenes, frame scale in FinnApplicationWindow)
    // and simply overflows the titlebar band it hangs from.
    Item {
        id: snapPopup
        x: root.width - width
        y: root.height + 6
        width: 264
        height: snapPopupCol.implicitHeight + 20
        z: 90
        visible: (root.snapLayoutPopupOpen || opacity > 0.01) && root.snapLayoutsEnabled
        opacity: root.snapLayoutPopupOpen ? 1.0 : 0.0
        scale: (root.snapLayoutPopupOpen || FinnTheme.reducedMotion) ? 1.0 : 0.97
        transformOrigin: Item.TopRight

        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: root.snapLayoutPopupOpen ? 110 : 80
                easing.type: root.snapLayoutPopupOpen ? Easing.OutCubic : Easing.InCubic
            }
        }
        Behavior on scale {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: root.snapLayoutPopupOpen ? 130 : 80
                easing.type: Easing.OutCubic
            }
        }

        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusMd
            color: FinnTheme.tile
            borderColor: FinnTheme.hair
            borderWidth: 0.7
            shadow: true
            shadowAlpha: FinnTheme.dark ? 44 : 22
        }

        // Absorb presses on popup padding/edges so they never reach the
        // window content underneath the popup.
        MouseArea {
            anchors.fill: parent
            hoverEnabled: true
            onEntered: {
                root.popupHovered = true
                root.refreshSnapPopupClose()
            }
            onExited: {
                root.popupHovered = false
                root.refreshSnapPopupClose()
            }
            onPressed: function(mouse) { mouse.accepted = true }
        }

        Column {
            id: snapPopupCol
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 10
            spacing: 8

            Text {
                text: qsTranslate("FinnOS", "Snap layout")
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                font.weight: Font.Medium
            }

            Grid {
                width: parent.width
                columns: 3
                columnSpacing: 8
                rowSpacing: 8

                // Panes are [x, y, w, h] fractions of the diagram; the
                // highlighted pane is where this window will land.
                Repeater {
                    model: [
                        { preset: 0, label: qsTranslate("FinnOS", "Left"),
                          panes: [[0, 0, 0.5, 1, 1], [0.5, 0, 0.5, 1, 0]] },
                        { preset: 1, label: qsTranslate("FinnOS", "Right"),
                          panes: [[0.5, 0, 0.5, 1, 1], [0, 0, 0.5, 1, 0]] },
                        { preset: 2, label: qsTranslate("FinnOS", "Wide left"),
                          panes: [[0, 0, 0.66, 1, 1], [0.66, 0, 0.34, 1, 0]] },
                        { preset: 3, label: qsTranslate("FinnOS", "Wide right"),
                          panes: [[0.34, 0, 0.66, 1, 1], [0, 0, 0.34, 1, 0]] },
                        { preset: 4, label: qsTranslate("FinnOS", "Thirds"),
                          panes: [[0, 0, 0.33, 1, 1], [0.33, 0, 0.33, 1, 0], [0.66, 0, 0.34, 1, 0]] },
                        { preset: 5, label: qsTranslate("FinnOS", "Quarters"),
                          panes: [[0, 0, 0.5, 0.5, 1], [0.5, 0, 0.5, 0.5, 0],
                                  [0.5, 0.5, 0.5, 0.5, 0], [0, 0.5, 0.5, 0.5, 0]] }
                    ]

                    delegate: Item {
                        id: tile
                        required property var modelData
                        readonly property bool tileHovered: tileArea.containsMouse
                        width: (snapPopupCol.width - 16) / 3
                        height: 58

                        FinnSquircle {
                            anchors.fill: parent
                            radius: FinnTheme.radiusSm
                            color: tile.tileHovered ? FinnTheme.surfaceHover : "transparent"
                            borderColor: tile.tileHovered ? FinnTheme.accent : FinnTheme.hairSoft
                            borderWidth: tile.tileHovered ? 1.2 : 0.7
                            specularRim: false
                            shadow: false
                        }

                        Item {
                            id: diagram
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: 7
                            height: 30

                            Repeater {
                                model: tile.modelData.panes
                                delegate: Rectangle {
                                    required property var modelData
                                    readonly property bool highlighted: modelData[4] === 1
                                    x: modelData[0] * diagram.width + 1.5
                                    y: modelData[1] * diagram.height + 1.5
                                    width: Math.max(4, modelData[2] * diagram.width - 3)
                                    height: Math.max(4, modelData[3] * diagram.height - 3)
                                    radius: 3
                                    color: highlighted
                                        ? FinnTheme.accent
                                        : FinnTheme.withAlpha(FinnTheme.ink,
                                                            FinnTheme.dark ? 0.20 : 0.12)
                                }
                            }
                        }

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 5
                            horizontalAlignment: Text.AlignHCenter
                            text: tile.modelData.label
                            color: tile.tileHovered ? FinnTheme.ink : FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            elide: Text.ElideRight
                        }

                        MouseArea {
                            id: tileArea
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                const chosen = tile.modelData.preset
                                root.closeSnapPopup()
                                root.snapLayoutRequested(chosen)
                            }
                        }
                    }
                }
            }
        }
    }
}
