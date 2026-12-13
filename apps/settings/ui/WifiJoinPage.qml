import QtQuick
import FinnUI 1.0

// Join a network the scan list cannot show: a hidden SSID, a WPA2/WPA3
// personal network or an enterprise network that needs a user name and a
// certificate. The security types carry their WPA names, the way the scan
// list and other systems show them. The password goes to the helper through
// stdin; the page never builds a command line from it.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    property string security: "wpa2-wpa3"
    property string eapMethod: "peap"
    readonly property bool open: security === "open"
    readonly property bool owe: security === "owe"
    readonly property bool noPassword: open || owe
    readonly property bool eap: security === "wpa2-eap" || security === "wpa3-eap"
    readonly property bool tls: eap && eapMethod === "tls"
    readonly property string securityHint: {
        if (security === "open")
            return qsTranslate("FinnOS", "No password. The traffic is not encrypted.")
        if (security === "owe")
            return qsTranslate("FinnOS", "No password. The traffic is encrypted with OWE.")
        if (security === "wpa3")
            return qsTranslate("FinnOS", "A password. Only WPA3 devices can join.")
        if (security === "wpa2-eap")
            return qsTranslate("FinnOS", "User name and password or certificate. Often with a CA certificate.")
        if (security === "wpa3-eap")
            return qsTranslate("FinnOS", "User name and password or certificate. Protected management frames are required.")
        return qsTranslate("FinnOS", "A password. Works with WPA2 and WPA3 devices.")
    }

    function reset() {
        ssidInput.text = ""
        passwordInput.text = ""
        userInput.text = ""
        caInput.text = ""
        certInput.text = ""
        keyInput.text = ""
        hiddenToggle.checked = false
        adminInput.text = ""
        security = "wpa2-wpa3"
        eapMethod = "peap"
    }

    onVisibleChanged: {
        if (visible) {
            reset()
            SettingsCtrl.clearWifiJoinMessage()
        } else {
            passwordInput.text = ""
            adminInput.text = ""
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Network")

        SettingsRow {
            title: qsTranslate("FinnOS", "Network name")
            SettingsTextField {
                id: ssidInput
                placeholder: qsTranslate("FinnOS", "Name")
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Hidden network")
            subtitle: qsTranslate("FinnOS", "The network does not broadcast its name.")
            showDivider: false

            FinnToggle {
                id: hiddenToggle
                anchors.verticalCenter: parent.verticalCenter
                Accessible.role: Accessible.CheckBox
                Accessible.name: qsTranslate("FinnOS", "Hidden network")
                Accessible.checked: checked
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Security")

        Item {
            width: parent.width
            implicitHeight: securityColumn.implicitHeight + 24
            height: implicitHeight

            Column {
                id: securityColumn
                x: 14
                y: 12
                width: parent.width - 28
                spacing: 8

                Flow {
                    width: parent.width
                    spacing: 6

                    FinnButton {
                        text: qsTranslate("FinnOS", "Open network")
                        checked: root.open
                        implicitHeight: 26
                        onClicked: root.security = "open"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Enhanced Open")
                        checked: root.owe
                        implicitHeight: 26
                        onClicked: root.security = "owe"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "WPA2/WPA3")
                        checked: root.security === "wpa2-wpa3"
                        implicitHeight: 26
                        onClicked: root.security = "wpa2-wpa3"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "WPA3")
                        checked: root.security === "wpa3"
                        implicitHeight: 26
                        onClicked: root.security = "wpa3"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "WPA2-Enterprise")
                        checked: root.security === "wpa2-eap"
                        implicitHeight: 26
                        onClicked: root.security = "wpa2-eap"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "WPA3-Enterprise")
                        checked: root.security === "wpa3-eap"
                        implicitHeight: 26
                        onClicked: root.security = "wpa3-eap"
                    }
                }

                Text {
                    width: parent.width
                    text: root.securityHint
                    wrapMode: Text.Wrap
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    lineHeight: 15
                    lineHeightMode: Text.FixedHeight
                }
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Login")
        visible: !root.noPassword

        SettingsRow {
            visible: root.eap
            title: qsTranslate("FinnOS", "Method")
            showDivider: true

            Row {
                spacing: 6
                FinnButton {
                    text: "PEAP"
                    checked: root.eapMethod === "peap"
                    implicitHeight: 26
                    onClicked: root.eapMethod = "peap"
                }
                FinnButton {
                    text: "TLS"
                    checked: root.eapMethod === "tls"
                    implicitHeight: 26
                    onClicked: root.eapMethod = "tls"
                }
            }
        }

        SettingsRow {
            visible: !root.tls
            title: qsTranslate("FinnOS", "Password")
            SettingsTextField {
                id: passwordInput
                echoMode: TextInput.Password
                placeholder: qsTranslate("FinnOS", "Wi-Fi password")
            }
        }

        SettingsRow {
            visible: root.eap
            title: qsTranslate("FinnOS", "User name")
            SettingsTextField {
                id: userInput
                placeholder: qsTranslate("FinnOS", "User name")
            }
        }

        SettingsRow {
            visible: root.tls
            title: qsTranslate("FinnOS", "Client certificate")
            subtitle: qsTranslate("FinnOS", "PEM file")
            SettingsTextField {
                id: certInput
                placeholder: "/home/user/client.pem"
            }
        }

        SettingsRow {
            visible: root.tls
            title: qsTranslate("FinnOS", "Private key")
            subtitle: qsTranslate("FinnOS", "Unencrypted PEM file")
            SettingsTextField {
                id: keyInput
                placeholder: "/home/user/client.key"
            }
        }

        SettingsRow {
            visible: root.eap
            title: qsTranslate("FinnOS", "CA certificate")
            subtitle: qsTranslate("FinnOS", "Empty: system store")
            showDivider: false

            SettingsTextField {
                id: caInput
                placeholder: "/etc/ssl/certs/…"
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
                id: adminInput
                echoMode: TextInput.Password
                placeholder: qsTranslate("FinnOS", "Administrator password")
            }
        }
    }

    Text {
        width: parent.width
        visible: SettingsCtrl.wifiJoinMessage.length > 0
        text: SettingsCtrl.wifiJoinMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

    Item {
        width: parent.width
        height: 30

        FinnButton {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: SettingsCtrl.wifiJoinBusy
                  ? qsTranslate("FinnOS", "Joining…")
                  : qsTranslate("FinnOS", "Connect")
            variant: "primary"
            implicitHeight: 26
            enabled: ssidInput.text.length > 0
                     && !SettingsCtrl.wifiJoinBusy
                     && (root.noPassword || root.tls || passwordInput.text.length > 0)
                     && (!root.eap || userInput.text.length > 0)
                     && (!root.tls || (certInput.text.length > 0 && keyInput.text.length > 0))
                     && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
            onClicked: SettingsCtrl.joinWifi(ssidInput.text, passwordInput.text,
                                             root.security, userInput.text,
                                             caInput.text, hiddenToggle.checked,
                                             adminInput.text, root.eapMethod,
                                             certInput.text, keyInput.text)
        }
    }
}
