import QtQuick
import FinnUI 1.0

// Network → VPN: the profiles NetworkManager already knows, one action per
// row, and a single field to import a WireGuard file. The window header
// carries the title and Back, so the page starts with the first section.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    onVisibleChanged: {
        if (visible) {
            SettingsCtrl.refreshVpn()
            SettingsCtrl.clearVpnMessage()
        } else {
            vpnAdminInput.text = ""
            vpnFileInput.text = ""
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Profiles")

        SettingsRow {
            visible: SettingsCtrl.vpnProfiles.length === 0
            title: qsTranslate("FinnOS", "No VPN profiles")
            subtitle: qsTranslate("FinnOS", "Import a WireGuard file to add one.")
            showDivider: false
        }

        Repeater {
            model: SettingsCtrl.vpnProfiles
            delegate: SettingsRow {
                width: parent.width
                title: modelData.name
                subtitle: (modelData.type === "wireguard"
                           ? qsTranslate("FinnOS", "WireGuard")
                           : qsTranslate("FinnOS", "VPN"))
                          + (modelData.active
                             ? "  ·  " + qsTranslate("FinnOS", "Connected")
                             : "")
                showDivider: index < SettingsCtrl.vpnProfiles.length - 1

                FinnButton {
                    text: modelData.active
                          ? qsTranslate("FinnOS", "Disconnect")
                          : qsTranslate("FinnOS", "Connect")
                    implicitHeight: 26
                    enabled: !SettingsCtrl.vpnBusy
                             && (!SettingsCtrl.sudoPasswordRequired
                                 || vpnAdminInput.text.length > 0)
                    anchors.verticalCenter: parent.verticalCenter
                    onClicked: {
                        if (modelData.active)
                            SettingsCtrl.vpnDisconnect(modelData.name, vpnAdminInput.text)
                        else
                            SettingsCtrl.vpnConnect(modelData.name, vpnAdminInput.text)
                    }
                }
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Import")

        SettingsRow {
            title: qsTranslate("FinnOS", "WireGuard file")
            showDivider: false

            SettingsTextField {
                id: vpnFileInput
                placeholder: "/home/user/vpn.conf"
            }

            FinnButton {
                text: qsTranslate("FinnOS", "Import")
                implicitHeight: 26
                enabled: vpnFileInput.text.length > 0
                         && !SettingsCtrl.vpnBusy
                         && (!SettingsCtrl.sudoPasswordRequired
                             || vpnAdminInput.text.length > 0)
                onClicked: SettingsCtrl.vpnImport(vpnFileInput.text, vpnAdminInput.text)
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Authentication")
        visible: SettingsCtrl.sudoPasswordRequired

        SettingsRow {
            title: qsTranslate("FinnOS", "Administrator password")
            showDivider: false

            SettingsTextField {
                id: vpnAdminInput
                echoMode: TextInput.Password
                placeholder: qsTranslate("FinnOS", "Administrator password")
            }
        }
    }

    Text {
        width: parent.width
        visible: SettingsCtrl.vpnMessage.length > 0
        text: SettingsCtrl.vpnMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }
}
