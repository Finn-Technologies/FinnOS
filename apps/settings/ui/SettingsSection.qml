import QtQuick
import FinnUI 1.0

// One section: a small label above a single card. Rows live inside the card
// and draw full-bleed hairlines; a section never nests another card.
Column {
    id: root
    property string title: ""
    property string description: ""
    default property alias content: body.data

    spacing: 8
    width: parent ? parent.width : 300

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
            font.pixelSize: 12
            font.weight: Font.Medium
            lineHeight: 16
            lineHeightMode: Text.FixedHeight
            elide: Text.ElideRight
        }

        Text {
            x: 4
            width: parent.width - 8
            visible: root.description.length > 0
            text: root.description
            color: FinnTheme.dim
            font.family: FinnTheme.fontFamily
            font.pixelSize: 11
            font.weight: Font.Normal
            lineHeight: 15
            lineHeightMode: Text.FixedHeight
            elide: Text.ElideRight
        }
    }

    FinnSquircle {
        width: parent.width
        height: body.implicitHeight
        radius: FinnTheme.radiusMd
        color: FinnTheme.tile
        borderColor: FinnTheme.hair
        borderWidth: 1
        specularRim: false

        Column {
            id: body
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            spacing: 0
        }
    }
}
