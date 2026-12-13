import QtQuick
import FinnUI 1.0

// Wi-Fi → Saved networks: the profiles NetworkManager keeps. The list fills
// the whole window and scrolls on its own; a row opens the profile page.
// The window header carries the title and Back.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    signal profileRequested(string name)

    // SettingsApp passes the height the list may use; the page cannot read
    // the window's Flickable from its own file.
    property real listHeight: 400

    Text {
        x: 4
        width: parent.width - 4
        visible: SettingsCtrl.wifiSavedMessage.length > 0
        text: SettingsCtrl.wifiSavedMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

    // The window header already says "Saved networks", so the card starts at
    // the top and the list gets the full height.
    SettingsSection {

        SettingsRow {
            visible: SettingsCtrl.wifiSavedNetworks.length === 0
            title: qsTranslate("FinnOS", "No saved networks")
            showDivider: false
        }

        Item {
            visible: SettingsCtrl.wifiSavedNetworks.length > 0
            width: parent.width
            height: savedList.height

            ListView {
                id: savedList
                width: parent.width
                height: Math.max(4 * 52, root.listHeight)
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                interactive: contentHeight > height
                model: SettingsCtrl.wifiSavedNetworks

                delegate: SettingsRow {
                    width: ListView.view.width
                    title: modelData.name
                    subtitle: modelData.active
                              ? qsTranslate("FinnOS", "Connected")
                              : (modelData.autoconnect
                                 ? qsTranslate("FinnOS", "Connects automatically")
                                 : qsTranslate("FinnOS", "Manual"))
                    showDivider: index < SettingsCtrl.wifiSavedNetworks.length - 1

                    FinnButton {
                        text: qsTranslate("FinnOS", "Open")
                        implicitHeight: 24
                        anchors.verticalCenter: parent.verticalCenter
                        onClicked: root.profileRequested(modelData.name)
                    }
                }
            }

            Rectangle {
                visible: savedList.contentHeight > savedList.height
                x: parent.width - 5
                y: savedList.visibleArea.yPosition * savedList.height
                width: 3
                height: Math.max(24, savedList.visibleArea.heightRatio * savedList.height)
                radius: 1.5
                color: FinnTheme.mute
                opacity: 0.45
            }
        }
    }
}
