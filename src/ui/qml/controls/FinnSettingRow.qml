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
        borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"
        borderWidth: 0.5
        specularRim: false
        radius: (!root.grouped || (root.isFirst && root.isLast)) ? FinnTheme.radiusSm : 2.0
    }

    Row {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 7
        spacing: 8

        FinnIcon {
            visible: root.iconName.length > 0
            name: root.iconName
            size: root.tvMode ? 20 : 15
            tint: FinnTheme.dim
            anchors.verticalCenter: parent.verticalCenter
        }

        Column {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(60, parent.width - trailingSlot.width - (root.iconName.length > 0 ? 28 : 8))
            spacing: 1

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

        Row {
            id: trailingSlot
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
        }
    }
}
