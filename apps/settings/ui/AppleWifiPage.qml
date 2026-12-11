import QtQuick
import FinnUI 1.0

// Apple iMac Wi-Fi: the Network subpage for Broadcom BCM43xx cards.
// One status card and one optional install card. Back returns to Network;
// there is no second Cancel action to learn.
Column {
    id: root
    signal back()

    width: parent ? parent.width : 540
    spacing: 12

    property string adminPassword: ""

    SettingsPageHeader {
        title: qsTranslate("FinnOS", "Apple Wi-Fi")
        description: qsTranslate("FinnOS", "Broadcom Wi-Fi in old iMacs.")

        FinnButton {
            text: qsTranslate("FinnOS", "Back")
            implicitHeight: 28
            onClicked: {
                root.adminPassword = ""
                applePasswordInput.text = ""
                root.back()
            }
        }
    }

    SettingsSection {
        SettingsRow {
            title: qsTranslate("FinnOS", "Chip")
            subtitle: SettingsCtrl.appleWifiChip
        }
        SettingsRow {
            title: qsTranslate("FinnOS", "Wi-Fi driver")
            subtitle: SettingsCtrl.appleWifiDriver
            showDivider: false
        }
    }

    Text {
        width: parent.width
        text: SettingsCtrl.appleWifiStatus
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

    SettingsSection {
        visible: SettingsCtrl.appleWifiCanInstall || SettingsCtrl.appleWifiCanInstallWl

        Item {
            width: parent.width
            implicitHeight: installColumn.implicitHeight + 24
            height: implicitHeight

            Column {
                id: installColumn
                x: 14
                y: 12
                width: parent.width - 28
                spacing: 8

                Text {
                    width: parent.width
                    text: SettingsCtrl.appleWifiCanInstallWl
                          ? qsTranslate("FinnOS", "This builds Broadcom's proprietary broadcom-wl driver from the AUR. The driver is not MIT-licensed. FinnOS's own code stays MIT.")
                          : qsTranslate("FinnOS", "This downloads Broadcom's proprietary b43 firmware. The firmware is not MIT-licensed. FinnOS's own code stays MIT.")
                    wrapMode: Text.Wrap
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    lineHeight: 16
                    lineHeightMode: Text.FixedHeight
                }

                TextInput {
                    id: applePasswordInput
                    visible: SettingsCtrl.sudoPasswordRequired
                    width: parent.width
                    height: visible ? 36 : 0
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    clip: true
                    onTextChanged: root.adminPassword = text

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Administrator password")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnButton {
                    text: SettingsCtrl.appleWifiInstalling
                          ? qsTranslate("FinnOS", "Installing…")
                          : qsTranslate("FinnOS", "Install")
                    variant: "primary"
                    implicitHeight: 26
                    enabled: !SettingsCtrl.appleWifiInstalling
                             && (!SettingsCtrl.sudoPasswordRequired || root.adminPassword.length > 0)
                    onClicked: SettingsCtrl.appleWifiCanInstallWl
                               ? SettingsCtrl.installAppleWifiWl(root.adminPassword)
                               : SettingsCtrl.installAppleWifiFirmware(root.adminPassword)
                }
            }
        }
    }

    Text {
        width: parent.width
        visible: SettingsCtrl.appleWifiInstallMessage.length > 0
        text: SettingsCtrl.appleWifiInstallMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

    Text {
        width: parent.width
        text: SettingsCtrl.appleWifiNeedsWl
              ? qsTranslate("FinnOS", "Driver proprietary · FinnOS code MIT")
              : qsTranslate("FinnOS", "Driver GPL-2.0 · Firmware proprietary · FinnOS code MIT")
        wrapMode: Text.Wrap
        color: FinnTheme.mute
        font.family: FinnTheme.fontFamily
        font.pixelSize: 11
        lineHeight: 15
        lineHeightMode: Text.FixedHeight
    }

    Connections {
        target: SettingsCtrl
        function onAppleWifiInstallFinished(ok, message) {
            root.adminPassword = ""
            applePasswordInput.text = ""
        }
    }
}
