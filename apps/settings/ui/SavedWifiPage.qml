import QtQuick
import FinnUI 1.0

// Wi-Fi → Saved networks → one profile: the state at a glance, the settings
// NetworkManager keeps per profile (automatic connect, priority, metered,
// MAC address) and Forget. The window header carries the profile name and
// Back, so the page starts with the first section.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    signal closed()

    property string networkName: ""
    property string adminPassword: ""

    // The profile comes from the background probe, so the page follows a
    // rename or a fresh state without a second query.
    readonly property var entry: {
        const list = SettingsCtrl.wifiSavedNetworks
        for (let i = 0; i < list.length; ++i) {
            if (list[i].name === root.networkName) return list[i]
        }
        return null
    }
    readonly property bool active: entry !== null && entry.active
    readonly property bool autoConnect: entry !== null && entry.autoconnect

    onVisibleChanged: {
        if (visible) {
            SettingsCtrl.loadWifiSavedProfile(root.networkName)
        } else {
            adminInput.text = ""
            root.adminPassword = ""
        }
    }

    onNetworkNameChanged: {
        if (visible) SettingsCtrl.loadWifiSavedProfile(root.networkName)
    }

    // Errors sit at the top, so a failed change stays visible without
    // scrolling past every setting.
    Text {
        width: parent.width
        visible: SettingsCtrl.wifiSavedMessage.length > 0
        text: SettingsCtrl.wifiSavedMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Profile")

        SettingsRow {
            title: qsTranslate("FinnOS", "Network")
            subtitle: root.networkName
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Status")
            showDivider: false

            Text {
                text: root.active
                      ? qsTranslate("FinnOS", "Connected")
                      : (root.autoConnect
                         ? qsTranslate("FinnOS", "Connects automatically")
                         : qsTranslate("FinnOS", "Manual"))
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                anchors.verticalCenter: parent.verticalCenter
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Options")

        SettingsRow {
            title: qsTranslate("FinnOS", "Connect automatically")
            subtitle: qsTranslate("FinnOS", "Join this network when it is in range.")

            // controlled: the knob follows the stored profile, so a failed
            // nmcli call snaps back instead of showing a state that is not
            // in NetworkManager.
            FinnToggle {
                anchors.verticalCenter: parent.verticalCenter
                controlled: true
                checked: root.autoConnect
                enabled: !SettingsCtrl.wifiSavedBusy
                onToggled: (v) => SettingsCtrl.setWifiAutoconnect(root.networkName, v,
                                                                  root.adminPassword)
                Accessible.role: Accessible.CheckBox
                Accessible.name: qsTranslate("FinnOS", "Connect automatically")
                Accessible.checked: checked
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Priority")
            subtitle: qsTranslate("FinnOS", "Higher wins when several saved networks are in range.")

            Row {
                spacing: 6
                FinnButton {
                    text: qsTranslate("FinnOS", "Low")
                    checked: SettingsCtrl.wifiSavedPriority < 0
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedPriority(root.networkName, -1,
                                                                 root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Normal")
                    checked: SettingsCtrl.wifiSavedPriority === 0
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedPriority(root.networkName, 0,
                                                                 root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "High")
                    checked: SettingsCtrl.wifiSavedPriority > 0
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedPriority(root.networkName, 1,
                                                                 root.adminPassword)
                }
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Metered network")
            subtitle: qsTranslate("FinnOS", "Counts as mobile data for apps and updates.")

            Row {
                spacing: 6
                FinnButton {
                    text: qsTranslate("FinnOS", "Automatic")
                    checked: SettingsCtrl.wifiSavedMetered === "unknown"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMetered(root.networkName, "unknown",
                                                                root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Metered")
                    checked: SettingsCtrl.wifiSavedMetered === "yes"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMetered(root.networkName, "yes",
                                                                root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Not metered")
                    checked: SettingsCtrl.wifiSavedMetered === "no"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMetered(root.networkName, "no",
                                                                root.adminPassword)
                }
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "MAC address")
            subtitle: qsTranslate("FinnOS", "Random and Stable hide the card address for this network.")

            Row {
                spacing: 6
                FinnButton {
                    text: qsTranslate("FinnOS", "Hardware")
                    checked: SettingsCtrl.wifiSavedMacMode === "preserve"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMacMode(root.networkName, "preserve",
                                                                root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Random")
                    checked: SettingsCtrl.wifiSavedMacMode === "random"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMacMode(root.networkName, "random",
                                                                root.adminPassword)
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Stable")
                    checked: SettingsCtrl.wifiSavedMacMode === "stable"
                    enabled: SettingsCtrl.wifiSavedProfileLoaded
                             && !SettingsCtrl.wifiSavedBusy
                    implicitHeight: 26
                    onClicked: SettingsCtrl.setWifiSavedMacMode(root.networkName, "stable",
                                                                root.adminPassword)
                }
            }
        }

        SettingsRow {
            visible: SettingsCtrl.sudoPasswordRequired
            title: qsTranslate("FinnOS", "Administrator password")
            showDivider: false

            SettingsTextField {
                id: adminInput
                echoMode: TextInput.Password
                placeholder: qsTranslate("FinnOS", "Administrator password")
                onTextChanged: root.adminPassword = text
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Actions")

        SettingsRow {
            title: qsTranslate("FinnOS", "Forget this network")
            subtitle: qsTranslate("FinnOS", "NetworkManager deletes the saved profile.")
            showDivider: false

            FinnButton {
                text: qsTranslate("FinnOS", "Forget")
                implicitHeight: 26
                enabled: !SettingsCtrl.wifiSavedBusy
                         && (!SettingsCtrl.sudoPasswordRequired
                             || root.adminPassword.length > 0)
                anchors.verticalCenter: parent.verticalCenter
                onClicked: {
                    SettingsCtrl.forgetWifi(root.networkName, root.adminPassword)
                    root.closed()
                }
            }
        }
    }

}
