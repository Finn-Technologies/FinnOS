import QtQuick
import FinnUI 1.0

Item {
    id: root
    property string message: ""
    property string severity: "info" // info | success | warning | error
    property bool shown: false

    implicitWidth: Math.min(420, messageLabel.implicitWidth + 48)
    implicitHeight: Math.max(40, messageLabel.height + 20)
    visible: opacity > 0.01
    opacity: shown ? 1.0 : 0.0
    Behavior on opacity {
        NumberAnimation {
            duration: FinnTheme.reducedMotion ? 90 : (root.shown ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose)
            easing.type: root.shown ? Easing.OutCubic : Easing.InCubic
        }
    }
    transform: Translate {
        y: (FinnTheme.reducedMotion || root.shown) ? 0 : 10
        Behavior on y {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: root.shown ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose
                easing.type: root.shown ? Easing.OutCubic : Easing.InCubic
            }
        }
    }

    HoverHandler {
        id: toastHover
        onHoveredChanged: {
            if (hovered) {
                hideTimer.stop()
            } else if (root.shown) {
                hideTimer.restart()
            }
        }
    }

    Timer {
        id: hideTimer
        interval: 2800
        onTriggered: {
            if (!toastHover.hovered) root.shown = false
        }
    }

    function showToast(text, sev, durationMs) {
        message = text
        severity = sev || "info"
        shown = true
        hideTimer.interval = durationMs || 2800
        hideTimer.restart()
    }

    FinnGlassPanel {
        anchors.fill: parent
        radius: FinnTheme.radiusMd
        fillColor: FinnTheme.tile
        borderColor: {
            if (root.severity === "error") return FinnTheme.danger
            if (root.severity === "warning") return FinnTheme.warning
            if (root.severity === "success") return FinnTheme.success
            return FinnTheme.hair
        }

        Row {
            width: Math.max(0, root.width - 32)
            anchors.centerIn: parent
            spacing: 8

            Rectangle {
                width: 8
                height: 8
                radius: 4
                anchors.verticalCenter: parent.verticalCenter
                color: {
                    if (root.severity === "error") return FinnTheme.danger
                    if (root.severity === "warning") return FinnTheme.warning
                    if (root.severity === "success") return FinnTheme.success
                    return FinnTheme.accent
                }
            }

            Text {
                id: messageLabel
                width: Math.max(0, parent.width - 16)
                text: root.message
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 13
                anchors.verticalCenter: parent.verticalCenter
            }
        }
    }
}
