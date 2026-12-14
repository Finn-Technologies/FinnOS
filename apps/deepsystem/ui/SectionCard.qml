import QtQuick
import FinnUI 1.0

// FinnOS settings section: crisp label + optional description above one rounded
// FinnSquircle card. Matches SettingsSection vocabulary across FinnOS apps.
Column {
    id: root
    property string title: ""
    property string description: ""
    property bool tvMode: false
    property int innerPadding: 0
    default property alias content: body.data

    spacing: tvMode ? 12 : 8
    width: parent ? parent.width : 480

    Column {
        width: parent.width
        visible: root.title.length > 0 || root.description.length > 0
        spacing: 2

        Text {
            x: 4
            width: parent.width - 8
            visible: root.title.length > 0
            text: root.title
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 18 : 12
            font.weight: Font.Medium
            elide: Text.ElideRight
        }

        Text {
            x: 4
            width: parent.width - 8
            visible: root.description.length > 0
            text: root.description
            color: FinnTheme.dim
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 15 : 11
            font.weight: Font.Normal
            wrapMode: Text.WordWrap
        }
    }

    FinnSquircle {
        width: parent.width
        height: body.implicitHeight + root.innerPadding * 2
        radius: FinnTheme.radiusMd
        color: FinnTheme.tile
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.75
        specularRim: false

        Column {
            id: body
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: root.innerPadding
            spacing: 0
        }
    }
}
