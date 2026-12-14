import QtQuick
import FinnUI 1.0

// Editorial stat card with clear label-to-value hierarchy.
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
    implicitHeight: tvMode ? 96 : 74
    radius: FinnTheme.radiusMd
    borderColor: FinnTheme.hairSoft
    borderWidth: 0.5

    Column {
        anchors.fill: parent
        anchors.leftMargin: 14
        anchors.rightMargin: 14
        anchors.topMargin: root.height < 70 ? 8 : 12
        anchors.bottomMargin: anchors.topMargin
        spacing: root.tvMode ? 14 : (root.height < 70 ? 4 : 8)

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
                width: parent.width - (root.iconName.length > 0 ? 20 : 0)
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        Row {
            id: valueRow
            spacing: 6
            width: parent.width
            clip: true

            Text {
                id: primaryTxt
                text: root.primaryValue
                textFormat: Text.PlainText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 22 : (root.height < 70 ? 15 : 18)
                font.weight: Font.Medium
                font.letterSpacing: -0.2
                maximumLineCount: 1
                elide: Text.ElideRight
                width: Math.min(implicitWidth, root.effectiveSuffix.length > 0 ? valueRow.width * 0.72 : valueRow.width)
            }

            Text {
                visible: root.effectiveSuffix.length > 0
                text: root.effectiveSuffix
                textFormat: Text.PlainText
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 16 : 13
                font.weight: Font.Normal
                maximumLineCount: 1
                elide: Text.ElideRight
                width: Math.max(0, valueRow.width - primaryTxt.width - 6)
                anchors.baseline: primaryTxt.baseline
            }
        }
    }
}
