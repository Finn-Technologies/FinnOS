import QtQuick
import FinnUI 1.0

// Grouped settings row: calm Apple-inspired hierarchy and generous horizontal padding.
Item {
    id: root
    property string title: ""
    property string subtitle: ""
    property string iconName: ""
    property bool grouped: true
    property bool flat: true
    property bool isFirst: true
    property bool isLast: true
    property bool tvMode: false
    default property alias trailingData: trailingSlot.data

    implicitHeight: subtitle.length > 0 ? (tvMode ? 68 : 50) : (tvMode ? 50 : 38)
    implicitWidth: 526

    FinnSquircle {
        visible: !root.flat
        anchors.fill: parent
        color: FinnTheme.tile
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false
        radius: (!root.grouped || (root.isFirst && root.isLast)) ? FinnTheme.radiusMd : 2.0
    }

    Item {
        anchors.fill: parent
        anchors.leftMargin: 14
        anchors.rightMargin: 14
        clip: true

        FinnIcon {
            id: leadingIcon
            visible: root.iconName.length > 0
            name: root.iconName
            size: root.tvMode ? 20 : 16
            tint: FinnTheme.dim
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
        }

        Row {
            id: trailingSlot
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8
        }

        Column {
            anchors.left: leadingIcon.visible ? leadingIcon.right : parent.left
            anchors.leftMargin: leadingIcon.visible ? 10 : 0
            anchors.right: trailingSlot.left
            anchors.rightMargin: trailingSlot.width > 0 ? 12 : 0
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2
            clip: true

            Text {
                text: root.title
                textFormat: Text.PlainText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 18 : 13
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: parent.width
            }

            Text {
                visible: root.subtitle.length > 0
                text: root.subtitle
                textFormat: Text.PlainText
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 14 : 11
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: parent.width
            }
        }
    }
}
