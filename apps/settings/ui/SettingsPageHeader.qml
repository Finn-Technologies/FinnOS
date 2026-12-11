import QtQuick
import FinnUI 1.0

// The one page header every Settings page uses: a title, a one-line
// description and optional actions. It is scrolled with the page rather than
// pinned as window chrome, and the page owns the horizontal inset.
Item {
    id: root
    property string title: ""
    property string description: ""
    default property alias actions: actionRow.data

    implicitHeight: 48
    implicitWidth: 300
    height: implicitHeight
    width: parent ? parent.width : implicitWidth

    Column {
        anchors.left: parent.left
        anchors.right: actionRow.left
        anchors.rightMargin: actionRow.width > 0 ? 12 : 0
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2

        Text {
            width: parent.width
            text: root.title
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 16
            font.weight: Font.Normal
            lineHeight: 22
            lineHeightMode: Text.FixedHeight
            elide: Text.ElideRight
        }

        Text {
            width: parent.width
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

    Row {
        id: actionRow
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
    }
}
