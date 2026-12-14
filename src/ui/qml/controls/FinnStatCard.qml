import QtQuick
import FinnUI 1.0

// Exact Figma Settings - About stat card (25:136..25:170: 258x70, r=6)
FinnCard {
    id: root
    property string label: ""
    property string primaryValue: ""
    property string mutedSuffix: ""
    property string secondaryValue: ""
    property string iconName: ""
    property bool tvMode: false

    readonly property string effectiveSuffix: mutedSuffix.length > 0 ? mutedSuffix : secondaryValue

    implicitWidth: 258
    implicitHeight: tvMode ? 96 : 70
    radius: FinnTheme.radiusSm

    Column {
        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 12
        anchors.topMargin: root.height < 70 ? 8 : 12
        anchors.bottomMargin: anchors.topMargin
        spacing: root.tvMode ? 16 : (root.height < 70 ? 6 : 12)

        Row {
            width: parent.width
            spacing: 6

            FinnIcon {
                visible: root.iconName.length > 0
                name: root.iconName
                size: root.tvMode ? 18 : 14
                tint: FinnTheme.mute
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: root.label
                textFormat: Text.PlainText
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 16 : 12
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: parent.width - (root.iconName.length > 0 ? 22 : 0)
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        Row {
            id: valueRow
            spacing: 5
            width: parent.width
            clip: true

            Text {
                id: primaryTxt
                text: root.primaryValue
                textFormat: Text.PlainText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 20 : 14
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: Math.min(implicitWidth, root.effectiveSuffix.length > 0 ? valueRow.width * 0.68 : valueRow.width)
            }

            Text {
                visible: root.effectiveSuffix.length > 0
                text: root.effectiveSuffix
                textFormat: Text.PlainText
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 16 : 14
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: Math.max(0, valueRow.width - primaryTxt.width - 5)
                anchors.baseline: primaryTxt.baseline
            }
        }
    }
}
