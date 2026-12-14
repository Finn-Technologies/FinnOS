import QtQuick

Item {
    id: root
    property string iconName: "info"
    property string headline: qsTranslate("FinnOS", "Nothing here")
    property string description: ""
    property string actionText: ""

    signal actionClicked()

    implicitWidth: 320
    implicitHeight: col.implicitHeight + 32

    Column {
        id: col
        anchors.centerIn: parent
        width: Math.min(parent.width - 32, 340)
        spacing: 10

        Rectangle {
            width: 44
            height: 44
            radius: FinnTheme.radiusLg
            color: FinnTheme.surfaceInput
            border.color: FinnTheme.hairSoft
            border.width: 0.5
            anchors.horizontalCenter: parent.horizontalCenter

            FinnIcon {
                anchors.centerIn: parent
                name: root.iconName
                size: 20
                tint: FinnTheme.mute
            }
        }

        Text {
            text: root.headline
            textFormat: Text.PlainText
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 15
            font.weight: Font.Medium
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            width: parent.width
        }

        Text {
            visible: root.description.length > 0
            text: root.description
            textFormat: Text.PlainText
            color: FinnTheme.mute
            font.family: FinnTheme.fontFamily
            font.pixelSize: 13
            font.weight: Font.Normal
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            width: parent.width
        }

        FinnButton {
            visible: root.actionText.length > 0
            text: root.actionText
            variant: "primary"
            anchors.horizontalCenter: parent.horizontalCenter
            onClicked: root.actionClicked()
        }
    }
}
