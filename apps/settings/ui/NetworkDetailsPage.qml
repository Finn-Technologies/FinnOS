import QtQuick
import FinnUI 1.0

// One Network subpage for the settings people actually change: IPv4, DNS and
// the hardware facts. Automatic is the default; the fields only appear in
// manual mode, so the page does not become a wall of inputs.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    property bool ipv4Manual: false
    property bool ipv4Disabled: false
    property bool dnsManual: false

    function syncFromController() {
        ipv4Manual = SettingsCtrl.networkDetailsIpv4Method === "manual"
        ipv4Disabled = SettingsCtrl.networkDetailsIpv4Method === "disabled"
        dnsManual = SettingsCtrl.networkDetailsDnsMode === "manual"
        ipv4Address.text = SettingsCtrl.networkDetailsAddress
        ipv4Netmask.text = SettingsCtrl.networkDetailsNetmask
        ipv4Gateway.text = SettingsCtrl.networkDetailsGateway
        dnsServers.text = SettingsCtrl.networkDetailsDnsServers
        dnsSearch.text = SettingsCtrl.networkDetailsSearchDomains
        mtuInput.text = SettingsCtrl.networkDetailsMtu > 0
                        ? String(SettingsCtrl.networkDetailsMtu) : ""
        clonedMacInput.text = SettingsCtrl.networkDetailsClonedMac
        hostnameInput.text = SettingsCtrl.hostnameName
    }

    onVisibleChanged: {
        if (visible) {
            SettingsCtrl.clearNetworkDetailsMessage()
            SettingsCtrl.refreshNetworkDetails()
            syncFromController()
        } else {
            adminInput.text = ""
        }
    }

    Connections {
        target: SettingsCtrl
        // Only a completed probe replaces the fields. A failed apply keeps the
        // user's input so they can correct it instead of starting over.
        function onNetworkDetailsChanged() { if (SettingsCtrl.networkDetailsBusy) adminInput.text = "" }
        function onNetworkDetailsProbed() {
            if (!SettingsCtrl.networkDetailsBusy) syncFromController()
        }
    }

    SettingsSection {
        visible: !SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            title: qsTranslate("FinnOS", "No active connection")
            subtitle: qsTranslate("FinnOS", "Connect to a network, then refresh.")
            showDivider: false

            FinnButton {
                text: qsTranslate("FinnOS", "Refresh")
                implicitHeight: 26
                onClicked: SettingsCtrl.refreshNetworkDetails()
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

    // A short result keeps its 20 px line; a long error grows the line instead
    // of painting over the rows below.
    Item {
        width: parent.width
        height: Math.max(20, messageText.implicitHeight)

        Text {
            id: messageText
            width: parent.width
            visible: SettingsCtrl.networkDetailsMessage.length > 0
            text: SettingsCtrl.networkDetailsMessage
            wrapMode: Text.Wrap
            color: FinnTheme.dim
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            lineHeight: 16
            lineHeightMode: Text.FixedHeight
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Connection")
        visible: SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            title: qsTranslate("FinnOS", "Name")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsName
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Device")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsDevice
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Type")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsType
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Connect automatically")
            showDivider: false
            FinnToggle {
                checked: SettingsCtrl.networkDetailsAutoconnect
                controlled: true
                enabled: !SettingsCtrl.networkDetailsBusy
                         && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
                anchors.verticalCenter: parent.verticalCenter
                onToggled: (v) => SettingsCtrl.setNetworkAutoconnect(v, adminInput.text)
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "IPv4")
        visible: SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            title: qsTranslate("FinnOS", "Configuration")
            Row {
                spacing: 6
                FinnButton {
                    text: qsTranslate("FinnOS", "Automatic")
                    checked: !root.ipv4Manual && !root.ipv4Disabled
                    implicitHeight: 26
                    onClicked: {
                        root.ipv4Manual = false
                        root.ipv4Disabled = false
                    }
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Manual")
                    checked: root.ipv4Manual
                    implicitHeight: 26
                    onClicked: {
                        root.ipv4Manual = true
                        root.ipv4Disabled = false
                    }
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Disabled")
                    checked: root.ipv4Disabled
                    implicitHeight: 26
                    onClicked: {
                        root.ipv4Manual = false
                        root.ipv4Disabled = true
                    }
                }
            }
        }

        SettingsRow {
            visible: !root.ipv4Manual && !root.ipv4Disabled
            title: qsTranslate("FinnOS", "Current address")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsAddress.length > 0
                      ? SettingsCtrl.networkDetailsAddress + " / " + SettingsCtrl.networkDetailsNetmask
                      : qsTranslate("FinnOS", "Automatic")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            visible: !root.ipv4Manual && !root.ipv4Disabled
            title: qsTranslate("FinnOS", "Gateway")
            showDivider: false
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsGateway.length > 0
                      ? SettingsCtrl.networkDetailsGateway
                      : qsTranslate("FinnOS", "Automatic")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            visible: root.ipv4Manual
            title: qsTranslate("FinnOS", "Address")
            SettingsTextField {
                id: ipv4Address
                placeholder: "192.168.1.50"
            }
        }

        SettingsRow {
            visible: root.ipv4Manual
            title: qsTranslate("FinnOS", "Subnet mask")
            SettingsTextField {
                id: ipv4Netmask
                placeholder: "255.255.255.0"
            }
        }

        SettingsRow {
            visible: root.ipv4Manual
            title: qsTranslate("FinnOS", "Gateway")
            showDivider: false
            SettingsTextField {
                id: ipv4Gateway
                placeholder: "192.168.1.1"
            }
        }

        Item {
            width: parent.width
            height: 44

            FinnButton {
                anchors.right: parent.right
                anchors.rightMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                text: SettingsCtrl.networkDetailsBusy
                      ? qsTranslate("FinnOS", "Applying…")
                      : qsTranslate("FinnOS", "Apply")
                Accessible.name: qsTranslate("FinnOS", "Apply IPv4")
                variant: "primary"
                implicitHeight: 26
                enabled: SettingsCtrl.networkDetailsAvailable
                         && !SettingsCtrl.networkDetailsBusy
                         && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
                onClicked: SettingsCtrl.applyNetworkIpv4(
                               root.ipv4Manual ? "manual"
                                               : (root.ipv4Disabled ? "disabled" : "auto"),
                               ipv4Address.text, ipv4Netmask.text, ipv4Gateway.text,
                               adminInput.text)
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "IPv6")
        visible: SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            title: qsTranslate("FinnOS", "Global address")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsIpv6Global.length > 0
                      ? SettingsCtrl.networkDetailsIpv6Global
                      : qsTranslate("FinnOS", "Unavailable")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Link-local")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsIpv6LinkLocal.length > 0
                      ? SettingsCtrl.networkDetailsIpv6LinkLocal
                      : qsTranslate("FinnOS", "Unavailable")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Gateway")
            showDivider: false
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsIpv6Gateway.length > 0
                      ? SettingsCtrl.networkDetailsIpv6Gateway
                      : qsTranslate("FinnOS", "Unavailable")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "DNS")
        visible: SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            visible: SettingsCtrl.networkDetailsIpv4Method === "disabled"
            title: qsTranslate("FinnOS", "IPv4 is disabled")
            subtitle: qsTranslate("FinnOS", "Enable IPv4 before changing DNS.")
        }

        SettingsRow {
            enabled: SettingsCtrl.networkDetailsIpv4Method !== "disabled"
            title: qsTranslate("FinnOS", "Configuration")
            Row {
                spacing: 6
                FinnButton {
                    text: qsTranslate("FinnOS", "Automatic")
                    checked: !root.dnsManual
                    implicitHeight: 26
                    onClicked: root.dnsManual = false
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Manual")
                    checked: root.dnsManual
                    implicitHeight: 26
                    onClicked: root.dnsManual = true
                }
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Current DNS")
            subtitle: SettingsCtrl.networkDetailsDnsMode === "manual"
                      ? qsTranslate("FinnOS", "Manual")
                      : qsTranslate("FinnOS", "From DHCP")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsDnsCurrent.length > 0
                      ? SettingsCtrl.networkDetailsDnsCurrent
                      : qsTranslate("FinnOS", "Unavailable")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            visible: root.dnsManual
            title: qsTranslate("FinnOS", "DNS servers")
            SettingsTextField {
                id: dnsServers
                placeholder: "1.1.1.1, 8.8.8.8"
            }
        }

        SettingsRow {
            visible: root.dnsManual
            title: qsTranslate("FinnOS", "Search domains")
            showDivider: false
            SettingsTextField {
                id: dnsSearch
                placeholder: "lan"
            }
        }

        Item {
            width: parent.width
            height: 44

            FinnButton {
                anchors.right: parent.right
                anchors.rightMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                text: SettingsCtrl.networkDetailsBusy
                      ? qsTranslate("FinnOS", "Applying…")
                      : qsTranslate("FinnOS", "Apply")
                Accessible.name: qsTranslate("FinnOS", "Apply DNS")
                variant: "primary"
                implicitHeight: 26
                enabled: SettingsCtrl.networkDetailsAvailable && SettingsCtrl.networkDetailsIpv4Method !== "disabled"
                         && !SettingsCtrl.networkDetailsBusy
                         && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
                onClicked: SettingsCtrl.applyNetworkDns(
                               root.dnsManual ? "manual" : "auto",
                               dnsServers.text, dnsSearch.text, adminInput.text)
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Hardware")
        visible: SettingsCtrl.networkDetailsAvailable

        SettingsRow {
            title: qsTranslate("FinnOS", "Driver")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsDriver
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "MAC address")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsMac.length > 0
                      ? SettingsCtrl.networkDetailsMac
                      : qsTranslate("FinnOS", "Unavailable")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Cloned MAC")
            subtitle: qsTranslate("FinnOS", "Takes effect when the connection comes up again.")
            Row {
                spacing: 8
                SettingsTextField {
                    id: clonedMacInput
                    width: 150
                    placeholder: qsTranslate("FinnOS", "Preserve")
                }
                FinnButton {
                    text: SettingsCtrl.networkDetailsBusy
                          ? qsTranslate("FinnOS", "Applying…")
                          : qsTranslate("FinnOS", "Apply")
                    Accessible.name: qsTranslate("FinnOS", "Apply cloned MAC")
                    variant: "primary"
                    implicitHeight: 26
                    enabled: SettingsCtrl.networkDetailsAvailable
                             && !SettingsCtrl.networkDetailsBusy
                             && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
                    onClicked: SettingsCtrl.applyNetworkClonedMac(clonedMacInput.text,
                                                                  adminInput.text)
                }
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "Link speed")
            Text {
                width: Math.min(220, root.width * 0.45)
                text: SettingsCtrl.networkDetailsSpeed
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        SettingsRow {
            title: qsTranslate("FinnOS", "MTU")
            subtitle: qsTranslate("FinnOS", "Bytes, 576–9000")
            showDivider: false
            Row {
                spacing: 8
                SettingsTextField {
                    id: mtuInput
                    width: 90
                    placeholder: qsTranslate("FinnOS", "Automatic")
                }
                FinnButton {
                    text: SettingsCtrl.networkDetailsBusy
                          ? qsTranslate("FinnOS", "Applying…")
                          : qsTranslate("FinnOS", "Apply")
                    Accessible.name: qsTranslate("FinnOS", "Apply MTU")
                    variant: "primary"
                    implicitHeight: 26
                    enabled: SettingsCtrl.networkDetailsAvailable
                             && /^[0-9]{3,4}$/.test(mtuInput.text)
                             && !SettingsCtrl.networkDetailsBusy
                             && (!SettingsCtrl.sudoPasswordRequired || adminInput.text.length > 0)
                    onClicked: SettingsCtrl.applyNetworkMtu(Number(mtuInput.text), adminInput.text)
                }
            }
        }
    }

    // Every interface, not only the active one. The Network page stays a short
    // summary; this list is the place for the details.
    SettingsSection {
        title: qsTranslate("FinnOS", "Interfaces")

        SettingsRow {
            visible: SettingsCtrl.networkInterfaces.length === 0
            title: qsTranslate("FinnOS", "No active network interfaces detected")
            showDivider: false
        }

        Repeater {
            model: SettingsCtrl.networkInterfaces
            delegate: SettingsRow {
                width: parent.width
                iconName: modelData.type === "Ethernet" ? "ethernet" : (modelData.type === "Wi-Fi" ? "wifi" : "globe")
                title: qsTranslate("FinnOS", modelData.type) + " (" + modelData.name + ")"
                subtitle: (modelData.ipv4.length > 0 ? modelData.ipv4 : qsTranslate("FinnOS", "No IPv4"))
                          + (modelData.ipv6.length > 0 ? "  ·  " + modelData.ipv6 : "")
                          + (modelData.mac.length > 0 ? "  ·  " + modelData.mac : "")
                showDivider: index < SettingsCtrl.networkInterfaces.length - 1

                Row {
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10

                    // Per interface: removing it from NetworkManager stops
                    // scan and connect for this card without touching the others.
                    FinnToggle {
                        visible: modelData.wifi === true
                        checked: modelData.managed === true
                        enabled: !SettingsCtrl.networkDetailsBusy
                                 && (!SettingsCtrl.sudoPasswordRequired
                                     || adminInput.text.length > 0)
                        onToggled: (v) => SettingsCtrl.setWifiDeviceManaged(
                                        modelData.name, v, adminInput.text)
                        Accessible.role: Accessible.CheckBox
                        Accessible.name: qsTranslate("FinnOS", "Wi-Fi for this interface")
                        Accessible.checked: checked
                    }

                    FinnBadge {
                        text: modelData.connected
                              ? qsTranslate("FinnOS", "Connected")
                              : (modelData.state.length > 0
                                 ? qsTranslate("FinnOS", modelData.state)
                                 : (modelData.up ? qsTranslate("FinnOS", "Link up")
                                                 : qsTranslate("FinnOS", "Disconnected")))
                        tone: modelData.connected ? "success" : "neutral"
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "System")

        SettingsRow {
            title: qsTranslate("FinnOS", "Hostname")
            subtitle: qsTranslate("FinnOS", "The name this device uses on the network.")
            showDivider: false

            Row {
                spacing: 8
                SettingsTextField {
                    id: hostnameInput
                    width: 160
                    placeholder: "finnos"
                }
                FinnButton {
                    text: SettingsCtrl.hostnameBusy
                          ? qsTranslate("FinnOS", "Applying…")
                          : qsTranslate("FinnOS", "Apply")
                    Accessible.name: qsTranslate("FinnOS", "Apply hostname")
                    variant: "primary"
                    implicitHeight: 26
                    enabled: hostnameInput.text.length > 0
                             && !SettingsCtrl.hostnameBusy
                             && (!SettingsCtrl.sudoPasswordRequired
                                 || adminInput.text.length > 0)
                    onClicked: SettingsCtrl.setHostname(hostnameInput.text, adminInput.text)
                }
            }
        }
    }

    Text {
        width: parent.width
        visible: SettingsCtrl.hostnameMessage.length > 0
        text: SettingsCtrl.hostnameMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }

}
