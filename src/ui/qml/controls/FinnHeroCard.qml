import QtQuick
import FinnUI 1.0

// Adaptive FinnOS Hero Card (Figma Settings - About 25:145 + optional action banner).
Item {
    id: root
    property string productName: "FinnOS"
    property string editionName: "1.0"
    property string title: ""
    property string subtitle: ""
    property string actionText: ""
    property string footerText: ""
    property bool footerAccent: false
    property bool wordmarkOnly: false
    property bool clickable: false
    property bool tvMode: false

    signal actionClicked()
    signal clicked()

    readonly property bool bannerMode: title.length > 0 || subtitle.length > 0 || actionText.length > 0

    implicitWidth: 258
    implicitHeight: bannerMode ? (tvMode ? 116 : 92) : 150
    activeFocusOnTab: clickable && !bannerMode

    FinnSpring {
        id: pressSpring
        preset: "snappy"
    }
    Component.onCompleted: pressSpring.snap(1.0)
    scale: root.clickable ? pressSpring.value : 1.0

    FinnSquircle {
        visible: !root.wordmarkOnly
        anchors.fill: parent
        radius: FinnTheme.radiusSm
        color: (root.clickable && cardMa.containsMouse)
            ? Qt.tint(FinnTheme.tile, FinnTheme.surfaceHover)
            : FinnTheme.tile
        borderColor: (root.clickable && cardMa.containsMouse)
            ? FinnTheme.withAlpha(FinnTheme.accent, 0.45)
            : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : FinnTheme.hair)
        borderWidth: (root.clickable && cardMa.containsMouse) ? 1.0 : 0.75
        specularRim: false
    }

    FinnFocusRing {
        shown: root.activeFocus && root.clickable && !root.bannerMode
        radiusValue: FinnTheme.radiusSm
        ringWidth: root.tvMode ? 3 : 2
    }

    // Centered Figma 25:145 Mark + Wordmark Mode (Regular Fixel Display, zero bold)
    Row {
        visible: !root.bannerMode
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: root.footerText.length > 0 ? -8 : 0
        spacing: 10

        FinnBootMark {
            width: 24
            height: 24
            color: root.wordmarkOnly ? (FinnTheme.dark ? "white" : "black") : FinnTheme.ink
            anchors.verticalCenter: parent.verticalCenter
        }

        Row {
            spacing: 5
            anchors.verticalCenter: parent.verticalCenter

            Text {
                text: root.productName
                color: root.wordmarkOnly ? (FinnTheme.dark ? "white" : "black") : FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }

            Text {
                text: root.editionName
                color: root.wordmarkOnly ? FinnTheme.withAlpha(FinnTheme.dark ? "white" : "black", 0.6) : FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }
        }
    }

    // Subtle interactive footer cue (e.g. Software Update entry on About hero card)
    Rectangle {
        visible: !root.bannerMode && root.footerText.length > 0
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 12
        height: 24
        width: footerRow.implicitWidth + 18
        radius: 12
        color: root.footerAccent
            ? FinnTheme.withAlpha(FinnTheme.accent, (root.clickable && cardMa.containsMouse) ? 0.20 : 0.13)
            : FinnTheme.withAlpha(FinnTheme.ink, (root.clickable && cardMa.containsMouse) ? 0.09 : 0.05)
        border.color: root.footerAccent
            ? FinnTheme.withAlpha(FinnTheme.accent, 0.30)
            : FinnTheme.withAlpha(FinnTheme.ink, 0.08)
        border.width: 0.5

        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: 160 }
        }

        Row {
            id: footerRow
            anchors.centerIn: parent
            spacing: 6

            Rectangle {
                visible: root.footerAccent
                width: 6
                height: 6
                radius: 3
                color: FinnTheme.accent
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: root.footerText
                color: root.footerAccent ? FinnTheme.accent : FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                font.weight: Font.Normal
                anchors.verticalCenter: parent.verticalCenter
            }

            FinnIcon {
                visible: root.clickable
                name: "chevron-right"
                size: 12
                tint: root.footerAccent ? FinnTheme.accent : FinnTheme.mute
                anchors.verticalCenter: parent.verticalCenter
                x: (root.clickable && cardMa.containsMouse) ? 2 : 0
                Behavior on x {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
                }
            }
        }
    }

    MouseArea {
        id: cardMa
        anchors.fill: parent
        enabled: root.clickable && !root.bannerMode
        hoverEnabled: true
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onPressed: { pressSpring.preset = "snappy"; pressSpring.target = 0.98 }
        onReleased: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
        onCanceled: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
        onClicked: root.clicked()
    }

    Keys.onReturnPressed: if (clickable && !bannerMode) clicked()
    Keys.onSpacePressed: if (clickable && !bannerMode) clicked()

    // Banner Mode (Mark + Title + Subtitle + Optional Action Button)
    Row {
        visible: root.bannerMode
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        spacing: 14

        FinnSquircle {
            width: root.tvMode ? 52 : 42
            height: root.tvMode ? 52 : 42
            radius: 12
            anchors.verticalCenter: parent.verticalCenter
            color: FinnTheme.withAlpha(FinnTheme.accent, 0.12)
            borderWidth: 0

            FinnBootMark {
                anchors.centerIn: parent
                width: root.tvMode ? 28 : 22
                height: root.tvMode ? 28 : 22
                color: FinnTheme.accent
            }
        }

        Column {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - (root.tvMode ? 66 : 56) - (heroBtn.visible ? heroBtn.width + 14 : 0)
            spacing: 4

            Text {
                text: root.title
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 22 : 16
                font.weight: Font.Normal
                elide: Text.ElideRight
                width: parent.width
            }

            Text {
                visible: root.subtitle.length > 0
                text: root.subtitle
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 15 : 12
                elide: Text.ElideRight
                width: parent.width
            }
        }

        FinnButton {
            id: heroBtn
            visible: root.actionText.length > 0
            text: root.actionText
            variant: "secondary"
            tvMode: root.tvMode
            anchors.verticalCenter: parent.verticalCenter
            onClicked: root.actionClicked()
        }
    }
}
