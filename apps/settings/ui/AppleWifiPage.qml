import QtQuick
import FinnUI 1.0

// Apple iMac Wi-Fi: the Network subpage for Broadcom BCM43xx cards.
// The window header carries the title, Back and Check again. The page keeps
// three cards at most: status, install, and one way out (restart or remove).
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    property string adminPassword: ""
    property string removePassword: ""
    // The module is on disk, but the card runs the old driver until the next
    // start. The page then drops the install card and shows one restart row.
    property bool restartNeeded: false
    property string restartTitle: qsTranslate("FinnOS", "Restart to load the driver")
    property bool lastActionRemoved: false

    onVisibleChanged: if (!visible) {
        root.adminPassword = ""
        root.removePassword = ""
        applePasswordInput.text = ""
        removePasswordInput.text = ""
        consent.checked = false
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
        visible: (SettingsCtrl.appleWifiCanInstall || SettingsCtrl.appleWifiCanInstallWl)
                 && !root.restartNeeded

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
                          ? qsTranslate("FinnOS", "This installs Broadcom's proprietary broadcom-wl driver from the package repository. The driver is not MIT-licensed. FinnOS's own code stays MIT.")
                          : qsTranslate("FinnOS", "This downloads Broadcom's proprietary b43 firmware. The firmware is not MIT-licensed. FinnOS's own code stays MIT.")
                    wrapMode: Text.Wrap
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    lineHeight: 16
                    lineHeightMode: Text.FixedHeight
                }

                SettingsRow {
                    visible: !SettingsCtrl.appleWifiInstalling
                    title: qsTranslate("FinnOS", "I accept the proprietary license")
                    showDivider: false
                    FinnToggle { id: consent }
                }

                // Only what is missing, so a ready machine shows no checklist.
                Repeater {
                    model: SettingsCtrl.appleWifiChecks
                    delegate: Text {
                        width: installColumn.width
                        height: modelData.ok || SettingsCtrl.appleWifiInstalling ? 0 : implicitHeight
                        visible: !modelData.ok && !SettingsCtrl.appleWifiInstalling
                        text: "!  " + modelData.label
                              + (modelData.hint ? " — " + modelData.hint : "")
                        wrapMode: Text.Wrap
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        lineHeight: 15
                        lineHeightMode: Text.FixedHeight
                    }
                }

                TextInput {
                    id: applePasswordInput
                    visible: SettingsCtrl.sudoPasswordRequired && !SettingsCtrl.appleWifiInstalling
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
                    enabled: consent.checked && !SettingsCtrl.appleWifiInstalling
                             && !SettingsCtrl.appleWifiRemoving
                             && (!SettingsCtrl.sudoPasswordRequired || root.adminPassword.length > 0)
                    onClicked: {
                        root.lastActionRemoved = false
                        SettingsCtrl.appleWifiCanInstallWl
                            ? SettingsCtrl.installAppleWifiWl(root.adminPassword)
                            : SettingsCtrl.installAppleWifiFirmware(root.adminPassword)
                    }
                }

                Text {
                    width: parent.width
                    visible: SettingsCtrl.appleWifiInstalling
                    text: qsTranslate("FinnOS", "Running for %1").arg(SettingsCtrl.appleWifiInstallElapsed)
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    lineHeight: 15
                    lineHeightMode: Text.FixedHeight
                }

                Text {
                    width: parent.width
                    visible: SettingsCtrl.appleWifiInstalling
                             && SettingsCtrl.appleWifiInstallProgress.length > 0
                    text: SettingsCtrl.appleWifiInstallProgress
                    wrapMode: Text.WrapAnywhere
                    maximumLineCount: 3
                    elide: Text.ElideRight
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                    lineHeight: 15
                    lineHeightMode: Text.FixedHeight
                }
            }
        }
    }

    SettingsSection {
        visible: root.restartNeeded

        Item {
            width: parent.width
            implicitHeight: restartColumn.implicitHeight + 24
            height: implicitHeight

            Column {
                id: restartColumn
                x: 14
                y: 12
                width: parent.width - 28
                spacing: 8

                Text {
                    width: parent.width
                    text: root.restartTitle
                    wrapMode: Text.Wrap
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    lineHeight: 18
                    lineHeightMode: Text.FixedHeight
                }

                FinnButton {
                    text: qsTranslate("FinnOS", "Restart now")
                    variant: "primary"
                    implicitHeight: 26
                    onClicked: SettingsCtrl.rebootForAppleWifi()
                }
            }
        }
    }

    SettingsSection {
        visible: SettingsCtrl.appleWifiCanRemove && !root.restartNeeded

        Item {
            width: parent.width
            implicitHeight: removeColumn.implicitHeight + 24
            height: implicitHeight

            Column {
                id: removeColumn
                x: 14
                y: 12
                width: parent.width - 28
                spacing: 8

                Text {
                    width: parent.width
                    text: qsTranslate("FinnOS", "Remove the proprietary driver. The kernel driver takes over after a restart.")
                    wrapMode: Text.Wrap
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    lineHeight: 16
                    lineHeightMode: Text.FixedHeight
                }

                TextInput {
                    id: removePasswordInput
                    visible: SettingsCtrl.sudoPasswordRequired && !SettingsCtrl.appleWifiRemoving
                    width: parent.width
                    height: visible ? 36 : 0
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    clip: true
                    onTextChanged: root.removePassword = text

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Administrator password")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnButton {
                    text: SettingsCtrl.appleWifiRemoving
                          ? qsTranslate("FinnOS", "Removing…")
                          : qsTranslate("FinnOS", "Remove driver")
                    implicitHeight: 26
                    enabled: !SettingsCtrl.appleWifiRemoving
                             && !SettingsCtrl.appleWifiInstalling
                             && (!SettingsCtrl.sudoPasswordRequired || root.removePassword.length > 0)
                    onClicked: {
                        root.lastActionRemoved = true
                        SettingsCtrl.removeAppleWifiWl(root.removePassword)
                    }
                }
            }
        }
    }

    SettingsSection {
        visible: SettingsCtrl.appleWifiHelperMissing

        SettingsRow {
            title: qsTranslate("FinnOS", "Installer missing")
            subtitle: qsTranslate("FinnOS", "/usr/local/bin/finn-apple-wifi is not installed.")
            showDivider: false
        }
    }

    Text {
        width: parent.width
        // While the clock runs and after a restart is queued, the card above
        // says it already; a second sentence would only repeat it.
        visible: SettingsCtrl.appleWifiInstallMessage.length > 0
                 && !SettingsCtrl.appleWifiInstalling && !root.restartNeeded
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

    FinnButton {
        text: qsTranslate("FinnOS", "Copy report")
        implicitHeight: 24
        onClicked: SettingsCtrl.copyAppleWifiReport()
    }

    Connections {
        target: SettingsCtrl
        function onAppleWifiInstallFinished(ok, message) {
            if (ok && SettingsCtrl.appleWifiNeedsWl) {
                root.restartTitle = root.lastActionRemoved
                    ? qsTranslate("FinnOS", "Restart to return to the in-kernel driver")
                    : qsTranslate("FinnOS", "Restart to load the driver")
                root.restartNeeded = true
            }
            root.lastActionRemoved = false
            consent.checked = false
            root.adminPassword = ""
            root.removePassword = ""
            applePasswordInput.text = ""
            removePasswordInput.text = ""
        }
    }
}
