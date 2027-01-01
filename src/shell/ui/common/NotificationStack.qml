import QtQuick
import FinnUI 1.0

// Exact Figma Notifications Component Set (2:169):
// 340x80 cards, r=20, cornerSmoothing=0.6, Light #FFFFFF@70% / Dark #414141@70%,
// with genuine receding 3-card stack (scale 1.0 / 0.90 / 0.81, vertical offset 0 / 15 / 29px).
Item {
    id: root
    property string formFactor: "desktop"
    property real expandedProgress: 0.0
    readonly property bool expanded: expandedProgress > 0.5

    readonly property int cardCount: Math.min(3, ShellNotifications.count)
    readonly property real collapsedHeight: cardCount <= 1 ? 84 : (cardCount === 2 ? 96 : 108)
    implicitHeight: collapsedHeight + (cardCount * 88 - collapsedHeight) * expandedProgress
    height: implicitHeight

    Behavior on expandedProgress {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 210; easing.type: Easing.OutQuart }
    }
    onExpandedProgressChanged: ShellCorona.setNotificationStackExpandProgress(expandedProgress)

    HoverHandler {
        onHoveredChanged: root.expandedProgress = hovered ? 1.0 : 0.0
    }

    Repeater {
        model: ShellNotifications
        delegate: Item {
            id: cardWrap
            visible: index < 3
            enabled: index === 0 || root.expanded
            property bool arrived: false
            Component.onCompleted: arrived = true
            PanelMotion { id: arrival; shown: cardWrap.arrived; travel: -12; compression: 0.025 }
            readonly property int depthIdx: index
            readonly property real collapsedScale: depthIdx === 0 ? 1.0 : (depthIdx === 1 ? 0.90 : 0.81)
            readonly property real targetScale: collapsedScale + (1.0 - collapsedScale) * root.expandedProgress
            readonly property real collapsedY: depthIdx === 0 ? 0 : (depthIdx === 1 ? 15 : 29)
            readonly property real targetY: collapsedY + (depthIdx * 88 - collapsedY) * root.expandedProgress

            width: root.width
            height: 80
            y: targetY + arrival.offset
            scale: targetScale * arrival.zoom
            z: 10 - depthIdx
            readonly property real restingOpacity: depthIdx === 0 ? 1 : (depthIdx === 1 ? 0.92 : 0.82)
            opacity: arrival.fade * (restingOpacity + (1 - restingOpacity) * root.expandedProgress)
            transformOrigin: Item.Top

            FinnGlassPanel {
                anchors.fill: parent
                radius: FinnTheme.radiusXl
                backdropBlur: !ShellCorona.waylandSession
                fillColor: FinnTheme.withAlpha(FinnTheme.dark ? "#161B26" : "#FFFFFF", FinnTheme.dark ? 0.64 : 0.60)
                borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.14) : FinnTheme.withAlpha("#000000", 0.08)
                shadow: true
                shadowAlpha: 14

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 12
                    opacity: depthIdx === 0 ? 1.0 : root.expandedProgress

                    // Left 40x40 app icon tile (Figma 2:177, r=10)
                    Rectangle {
                        width: 40
                        height: 40
                        radius: 10
                        anchors.verticalCenter: parent.verticalCenter
                        color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.14) : FinnTheme.withAlpha("#000000", 0.06)

                        FinnIcon {
                            anchors.centerIn: parent
                            name: icon
                            size: 26
                            monochrome: false
                        }
                    }

                    // Middle Title (16px) + Description (14px) (Figma 2:183, 2:184)
                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(80, parent.width - 104)
                        spacing: 3

                        Text {
                            text: summary
                            textFormat: Text.PlainText
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 15
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: parent.width
                        }

                        Text {
                            text: body
                            textFormat: Text.PlainText
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            elide: Text.ElideRight
                            maximumLineCount: 2
                            wrapMode: Text.WordWrap
                            width: parent.width
                        }
                    }

                    // Right timestamp + 32x32 dismiss button (Figma 2:179, 2:181)
                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 4

                        Text {
                            text: timeLabel
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            anchors.horizontalCenter: parent.horizontalCenter
                        }

                        FinnIconButton {
                            iconName: "x"
                            buttonSize: 30
                            iconSize: 14
                            radius: FinnTheme.radiusMd
                            iconColor: FinnTheme.ink
                            onClicked: ShellNotifications.dismiss(notifId)
                        }
                    }
                }
            }
        }
    }
}
