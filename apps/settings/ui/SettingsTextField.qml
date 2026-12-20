import QtQuick
import FinnUI 1.0

// A compact, flat input for a SettingsRow's trailing area. The row keeps the
// label; the field only holds the value, so the page stays a list of rows.
Rectangle {
    id: root
    property alias text: input.text
    property string placeholder: ""
    property int echoMode: TextInput.Normal

    width: 220
    height: 30
    radius: 6
    color: "transparent"
    border.color: FinnTheme.hair
    border.width: 1

    TextInput {
        id: input
        anchors.fill: parent
        anchors.leftMargin: 8
        anchors.rightMargin: 8
        verticalAlignment: TextInput.AlignVCenter
        color: FinnTheme.ink
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        clip: true
        selectByMouse: true
        activeFocusOnTab: true
        Accessible.name: root.placeholder
        echoMode: root.echoMode

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: root.placeholder
            color: FinnTheme.mute
            font: parent.font
            visible: parent.text.length === 0
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.RightButton
            onPressed: function(mouse) {
                mouse.accepted = true
                var w = root.Window.window
                if (!w || typeof w.textContextMenuItems !== "function") return
                input.forceActiveFocus()
                w.showContextMenuFor(input, this, mouse.x, mouse.y,
                    w.textContextMenuItems(input), function(act) {
                        w.handleTextContextAction(act, input)
                    })
            }
        }
    }
}
