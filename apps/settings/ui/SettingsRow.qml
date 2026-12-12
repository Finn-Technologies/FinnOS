import QtQuick
import FinnUI 1.0

// The one settings row: title, optional subtitle, optional leading glyph and
// a trailing control. Rows are not clickable by default; the page adds a
// MouseArea when a row leads somewhere.
Item {
    id: root
    property string title: ""
    property string subtitle: ""
    property string iconName: ""
    property bool showDivider: true
    property bool dense: false
    default property alias trailingData: trailingRow.data

    implicitWidth: 300
    readonly property int minimumRowHeight: subtitle.length > 0 ? 52 : (dense ? 44 : 48)
    implicitHeight: Math.max(minimumRowHeight, labels.implicitHeight + 14, trailingRow.implicitHeight + 12)
    height: implicitHeight
    width: parent ? parent.width : implicitWidth

    FinnIcon {
        id: leadingIcon
        visible: root.iconName.length > 0
        name: root.iconName
        size: 16
        tint: FinnTheme.dim
        x: 14
        anchors.verticalCenter: parent.verticalCenter
    }

    Row {
        id: trailingRow
        anchors.right: parent.right
        anchors.rightMargin: 14
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
    }

    Column {
        id: labels
        anchors.left: leadingIcon.visible ? leadingIcon.right : parent.left
        anchors.leftMargin: leadingIcon.visible ? 10 : 14
        anchors.right: trailingRow.left
        anchors.rightMargin: trailingRow.width > 0 ? 12 : 14
        anchors.verticalCenter: parent.verticalCenter
        spacing: 2

        Text {
            width: parent.width
            text: root.title
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 14
            font.weight: Font.Normal
            lineHeight: 20
            lineHeightMode: Text.FixedHeight
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }

        Text {
            width: parent.width
            visible: root.subtitle.length > 0
            text: root.subtitle
            color: FinnTheme.dim
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            font.weight: Font.Normal
            lineHeight: 16
            lineHeightMode: Text.FixedHeight
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }
    }

    Rectangle {
        visible: root.showDivider
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 1
        color: FinnTheme.hair
    }
}
