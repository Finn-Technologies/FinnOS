import QtQuick
import FinnUI 1.0

// Capture — Focused native screenshot utility with delay selector,
// live preview stage, clipboard copy, and instant save to ~/Pictures/Screenshots.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 780
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 520
    appTitle: qsTranslate("FinnOS", "Capture")
    pageTitle: qsTranslate("FinnOS", "Capture")
    navItems: []
    showSidebarSearch: false

    property int delaySecs: 0
    readonly property bool hasCapture: CaptureCtrl.lastImagePath.length > 0

    function fileNameOf(path) {
        if (!path) return ""
        const idx = path.lastIndexOf("/")
        return idx >= 0 ? path.slice(idx + 1) : path
    }

    Connections {
        target: CaptureCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
    }

    Shortcut {
        sequences: [StandardKey.Copy]
        enabled: win.hasCapture && !CaptureCtrl.capturing
        onActivated: CaptureCtrl.copyToClipboard()
    }

    headerActions: [
        // Quiet segmented delay picker: Now / 3s / 5s
        FinnSquircle {
            width: delayRow.implicitWidth + 4
            height: 28
            radius: FinnTheme.radiusSm
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.6
            specularRim: false

            Row {
                id: delayRow
                anchors.centerIn: parent
                spacing: 2

                Repeater {
                    model: [
                        { secs: 0, label: qsTranslate("FinnOS", "Now") },
                        { secs: 3, label: "3s" },
                        { secs: 5, label: "5s" }
                    ]
                    delegate: FinnSquircle {
                        width: modelData.secs === 0 ? 40 : 30
                        height: 24
                        radius: 5
                        readonly property bool active: win.delaySecs === modelData.secs
                        color: active
                            ? (FinnTheme.dark ? FinnTheme.tileOn : FinnTheme.tile)
                            : (dMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                        borderColor: active ? FinnTheme.hairSoft : "transparent"
                        borderWidth: active ? 0.5 : 0
                        specularRim: false

                        Text {
                            anchors.centerIn: parent
                            text: modelData.label
                            color: active ? FinnTheme.ink : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: active ? Font.Medium : Font.Normal
                        }

                        MouseArea {
                            id: dMa
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: !CaptureCtrl.capturing
                            cursorShape: Qt.PointingHandCursor
                            onClicked: win.delaySecs = modelData.secs
                        }
                    }
                }
            }
        },
        FinnButton {
            text: qsTranslate("FinnOS", "Copy")
            iconName: "copy"
            enabled: win.hasCapture && !CaptureCtrl.capturing
            implicitHeight: 28
            onClicked: CaptureCtrl.copyToClipboard()
        },
        FinnButton {
            visible: win.hasCapture
            text: CaptureCtrl.capturing ? qsTranslate("FinnOS", "Capturing…") : qsTranslate("FinnOS", "Capture")
            variant: "primary"
            enabled: !CaptureCtrl.capturing
            implicitHeight: 28
            onClicked: CaptureCtrl.captureNow(win.delaySecs)
        }
    ]

    Column {
        anchors.fill: parent
        spacing: 10

        // Preview Stage
        FinnSquircle {
            width: parent.width
            height: Math.max(120, parent.height - 32)
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.6
            specularRim: false
            clip: true

            Image {
                id: previewImage
                visible: opacity > 0.01
                opacity: CaptureCtrl.lastImageUrl.length > 0 ? 1.0 : 0.0
                Behavior on opacity {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: FinnTheme.motionNote; easing.type: Easing.OutCubic }
                }
                anchors.fill: parent
                anchors.margins: 18
                source: CaptureCtrl.lastImageUrl
                fillMode: Image.PreserveAspectFit
                smooth: true
            }

            FinnEmptyState {
                visible: CaptureCtrl.lastImageUrl.length === 0
                anchors.fill: parent
                iconName: "desktop"
                headline: qsTranslate("FinnOS", "Ready to capture")
                actionText: CaptureCtrl.capturing ? qsTranslate("FinnOS", "Capturing…") : qsTranslate("FinnOS", "Capture")
                onActionClicked: if (!CaptureCtrl.capturing) CaptureCtrl.captureNow(win.delaySecs)
            }
        }

        // Quiet Footer Strip
        Item {
            width: parent.width
            height: 22

            Row {
                anchors.left: parent.left
                anchors.leftMargin: 2
                anchors.right: modeLabel.left
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 7

                Rectangle {
                    width: 6
                    height: 6
                    radius: 3
                    anchors.verticalCenter: parent.verticalCenter
                    color: win.hasCapture ? FinnTheme.accent : FinnTheme.mute
                    opacity: win.hasCapture ? 1.0 : 0.45
                }

                Text {
                    width: Math.max(40, parent.width - 14)
                    text: win.hasCapture
                        ? win.fileNameOf(CaptureCtrl.lastImagePath)
                        : "~/Pictures/Screenshots"
                    textFormat: Text.PlainText
                    color: win.hasCapture ? FinnTheme.ink : FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                    elide: Text.ElideMiddle
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            Text {
                id: modeLabel
                anchors.right: parent.right
                anchors.rightMargin: 2
                anchors.verticalCenter: parent.verticalCenter
                text: win.delaySecs > 0
                    ? qsTranslate("FinnOS", "Full screen · %1s delay").arg(win.delaySecs)
                    : qsTranslate("FinnOS", "Full screen")
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
            }
        }
    }
}
