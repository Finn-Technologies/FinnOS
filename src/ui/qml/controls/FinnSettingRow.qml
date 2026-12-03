import QtQuick
import FinnUI 1.0

// FinnUI Settings row aligned with Settings -> Sound (Figma 71:239..71:358):
// 32px single-line height, 12px Regular Fixel Display, 10px left / 7px right margins,
// flush inside a grouped FinnCard (flat: true by default when grouped).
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

    implicitHeight: subtitle.length > 0 ? (tvMode ? 64 : 44) : (tvMode ? 48 : 32)
    implicitWidth: 526

    FinnSquircle {
        visible: !root.flat
        anchors.fill: parent
        color: FinnTheme.tile
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false
        radius: (!root.grouped || (root.isFirst && root.isLast)) ? FinnTheme.radiusSm : 2.0
    }

    Item {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 7
        clip: true

        FinnIcon {
            id: leadingIcon
            visible: root.iconName.length > 0
            name: root.iconName
            size: root.tvMode ? 20 : 15
            tint: FinnTheme.dim
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
        }

        Row {
            id: trailingSlot
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
        }

        Column {
            anchors.left: leadingIcon.visible ? leadingIcon.right : parent.left
            anchors.leftMargin: leadingIcon.visible ? 8 : 0
            anchors.right: trailingSlot.left
            anchors.rightMargin: trailingSlot.width > 0 ? 10 : 0
            anchors.verticalCenter: parent.verticalCenter
            spacing: 1
            clip: true

            Text {
                text: root.title
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 18 : 12
                font.weight: Font.Normal
                elide: Text.ElideRight
                width: parent.width
            }

            Text {
                visible: root.subtitle.length > 0
                text: root.subtitle
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 14 : 11
                font.weight: Font.Normal
                elide: Text.ElideRight
                width: parent.width
            }
        }
    }
}
