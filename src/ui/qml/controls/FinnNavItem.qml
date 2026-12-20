import QtQuick
import FinnUI 1.0

// Quiet Apple-inspired sidebar navigation row across Desktop, Tablet rail, Mobile, and TV.
Item {
    id: root
    property string label: ""
    property string iconName: ""
    property color accentColor: FinnTheme.accent
    property color badgeColor: FinnTheme.accent
    property color iconTint: "transparent"
    property bool useBadgeCircle: true
    property bool useAvatar: false
    property string avatarColorId: ""
    property bool selected: false
    property bool compactRail: false
    property bool tvMode: false
    property bool mobileMode: false

    signal clicked()

    implicitWidth: compactRail ? 48 : 216
    implicitHeight: tvMode ? 52 : (mobileMode ? 46 : (compactRail ? 44 : 34))
    activeFocusOnTab: true

    FinnSpring {
        id: pressSpring
        preset: "snappy"
    }
    Component.onCompleted: pressSpring.snap(1.0)
    scale: pressSpring.value

    Rectangle {
        anchors.fill: parent
        radius: root.mobileMode ? 10 : FinnTheme.radiusMd
        border.color: root.activeFocus ? root.accentColor : "transparent"
        border.width: root.activeFocus ? (root.tvMode ? 3.0 : 1.5) : 0
        color: {
            if (root.selected) {
                return FinnTheme.withAlpha(root.accentColor, FinnTheme.dark ? 0.22 : 0.11)
            }
            if (ma.containsPress) return FinnTheme.surfacePressed
            if (ma.containsMouse) return FinnTheme.surfaceHover
            return "transparent"
        }

        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
        }
    }

    // Subtle left accent bar in compact tablet rail mode
    Rectangle {
        visible: root.compactRail && root.selected
        width: 3
        height: 18
        radius: 1.5
        color: root.accentColor
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
    }

    Item {
        anchors.fill: parent
        anchors.leftMargin: root.compactRail ? 0 : (root.mobileMode ? 12 : 8)
        anchors.rightMargin: root.compactRail ? 0 : (root.mobileMode ? 12 : 10)

        Item {
            id: iconWell
            width: root.tvMode ? 32 : (root.mobileMode ? 28 : 22)
            height: width
            anchors.verticalCenter: parent.verticalCenter
            x: root.compactRail ? Math.round((parent.width - width) / 2) : 0

            Rectangle {
                visible: !root.useAvatar && root.useBadgeCircle
                anchors.fill: parent
                radius: root.tvMode ? 8 : 6
                color: root.badgeColor
            }

            FinnIcon {
                visible: !root.useAvatar
                anchors.centerIn: parent
                name: root.iconName
                size: root.useBadgeCircle
                    ? (root.tvMode ? 18 : (root.mobileMode ? 16 : 13))
                    : (root.tvMode ? 22 : (root.mobileMode ? 20 : 16))
                tint: root.useBadgeCircle
                    ? FinnTheme.fill
                    : (root.iconTint.a > 0
                        ? root.iconTint
                        : (root.selected ? FinnTheme.on : FinnTheme.dim))
            }

            FinnAvatar {
                visible: root.useAvatar
                anchors.fill: parent
                colorId: root.avatarColorId
            }
        }

        Text {
            visible: !root.compactRail
            anchors.verticalCenter: parent.verticalCenter
            anchors.left: iconWell.right
            anchors.leftMargin: root.mobileMode ? 12 : 9
            anchors.right: mobileChevron.visible ? mobileChevron.left : parent.right
            anchors.rightMargin: mobileChevron.visible ? 8 : 0
            text: root.label
            color: root.selected
                ? (root.useBadgeCircle ? FinnTheme.ink : FinnTheme.on)
                : FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 20 : (root.mobileMode ? 15 : 13)
            font.weight: root.selected ? Font.Medium : Font.Normal
            maximumLineCount: 1
            elide: Text.ElideRight
        }

        FinnIcon {
            id: mobileChevron
            visible: root.mobileMode && !root.compactRail
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-right"
            size: 14
            tint: FinnTheme.mute
        }
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPressed: { pressSpring.target = 0.985 }
        onReleased: { pressSpring.target = 1.0 }
        onCanceled: { pressSpring.target = 1.0 }
        onClicked: root.clicked()
    }

    Keys.onReturnPressed: clicked()
    Keys.onSpacePressed: clicked()
}
