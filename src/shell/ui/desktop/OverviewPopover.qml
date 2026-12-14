import QtQuick
import FinnUI 1.0

// Plasma Overview-style Open Windows Switcher Popover
Item {
    id: root
    property bool shown: false

    width: 520
    height: 300
    focus: shown
    visible: openSpring.value > 0.01

    Keys.onEscapePressed: function(event) {
        ShellCorona.closePanels()
        event.accepted = true
    }
    opacity: Math.max(0.0, Math.min(1.0, openSpring.value))
    transform: Translate { y: (1.0 - openSpring.value) * 8 }
    scale: 0.985 + 0.015 * openSpring.value

    FinnSpring {
        id: openSpring
        preset: "snappy"
        onValueChanged: {
            const topLeft = root.mapToItem(null, 0, 0)
            const bottomRight = root.mapToItem(null, root.width, root.height)
            const scale = Math.abs(bottomRight.x - topLeft.x) / root.width
            ShellCorona.setPopoverBlurGeometry("windows", topLeft.x, topLeft.y,
                Math.abs(bottomRight.x - topLeft.x), Math.abs(bottomRight.y - topLeft.y),
                12 * scale, value)
        }
    }
    Component.onCompleted: openSpring.snap(shown ? 1.0 : 0.0)
    onShownChanged: openSpring.target = shown ? 1.0 : 0.0

    FinnGlassPanel {
        anchors.fill: parent
        radius: FinnTheme.radiusLg
        shadow: false
        backdropBlur: !ShellCorona.waylandSession

        MouseArea { anchors.fill: parent }

        Column {
            anchors.fill: parent
            anchors.margins: 16
            spacing: 12

            Text {
                text: qsTranslate("FinnOS", "Open Windows")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 15
            }

            FinnEmptyState {
                visible: ShellCorona.openWindows.length === 0
                width: parent.width
                height: 220
                iconName: "view-open-windows"
                headline: qsTranslate("FinnOS", "No open windows")
                description: qsTranslate("FinnOS", "Launch an app from the dock or Home menu")
                actionText: "Open Home"
                onActionClicked: ShellCorona.openPanel("home")
            }

            Flickable {
                visible: ShellCorona.openWindows.length > 0
                width: parent.width
                height: parent.height - 32
                contentHeight: winGrid.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Grid {
                    id: winGrid
                    width: parent.width
                    columns: 2
                    spacing: 12

                    Repeater {
                        model: ShellCorona.openWindows
                        delegate: FinnCard {
                            width: 238
                            height: 84
                            clickable: true
                            selected: modelData.activated
                            onClicked: ShellCorona.activateWindow(modelData.id)

                            Row {
                                anchors.fill: parent
                                anchors.margins: 12
                                spacing: 12

                                FinnIcon {
                                    name: modelData.icon || modelData.appId || "window"
                                    size: 28
                                    monochrome: false
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Column {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 136
                                    spacing: 4
                                    Text {
                                        text: modelData.title
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 13
                                        elide: Text.ElideRight
                                        width: parent.width
                                    }
                                    Text {
                                        text: modelData.minimized ? qsTranslate("FinnOS", "Minimized") : (modelData.activated ? qsTranslate("FinnOS", "Active") : qsTranslate("FinnOS", "Background"))
                                        color: FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                    }
                                }

                                FinnIconButton {
                                    iconName: "x"
                                    buttonSize: 24
                                    iconSize: 12
                                    dangerHover: true
                                    anchors.verticalCenter: parent.verticalCenter
                                    onClicked: ShellCorona.closeWindow(modelData.id)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
