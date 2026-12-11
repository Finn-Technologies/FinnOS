import QtQuick
import FinnUI 1.0

Item {
    id: root
    property bool active: false
    property bool tvMode: false
    property color groupBg: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
    property color groupBorder: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"

    signal backRequested()

    implicitHeight: Math.max(viewportHeight, contentCol.implicitHeight)

    property bool installDrawerOpen: false
    property bool passwordWarning: false

    property bool detailsOpen: false
    readonly property bool busy: SettingsCtrl.updateChecking || SettingsCtrl.updateApplying
    readonly property bool offer: SettingsCtrl.updateAvailable && !SettingsCtrl.updateStaged
    onActiveChanged: if (!active) installDrawerOpen = false
    onOfferChanged: if (!offer) installDrawerOpen = false
    onInstallDrawerOpenChanged: {
        passwordWarning = false
        if (!installDrawerOpen) updAdminPw.clear()
    }

    component SectionIconBadge: FinnSquircle {
        property string iconName: "info"
        property color badgeTint: root.ink
        property int badgeSize: root.tvMode ? 32 : 26
        width: badgeSize
        height: badgeSize
        radius: 7
        color: FinnTheme.withAlpha(badgeTint, 0.14)
        borderColor: FinnTheme.withAlpha(badgeTint, 0.24)
        borderWidth: 0.5
        specularRim: false

        FinnIcon {
            anchors.centerIn: parent
            name: parent.iconName
            size: root.tvMode ? 18 : 14
            tint: parent.badgeTint
        }
    }

    // Reusable info row with leading icon
    component InfoIconRow: Item {
        property string iconName: "info"
        property string label: ""
        property string value: ""
        property bool showDivider: true
        property color valueColor: root.secondary
        width: parent ? parent.width : 0
        height: root.tvMode ? 40 : 34

        Row {
            x: 12
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            FinnIcon {
                name: parent.parent.iconName
                size: root.tvMode ? 17 : 14
                tint: root.secondary
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: parent.parent.label
                color: root.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 15 : 12
                font.weight: Font.Normal
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        Text {
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(260, parent.width * 0.52)
            horizontalAlignment: Text.AlignRight
            elide: Text.ElideRight
            text: parent.value
            color: parent.valueColor
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 15 : 12
            font.weight: Font.Normal
        }

        FinnDivider {
            visible: parent.showDivider
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.leftMargin: 34
            anchors.right: parent.right
        }
    }

    property real viewportHeight: 540
    readonly property bool animated: active && !FinnTheme.reducedMotion && (offer || busy)
    readonly property bool compact: offer || detailsOpen || SettingsCtrl.updateSections.length > 0
    readonly property string version: offer && SettingsCtrl.availableVersion ? SettingsCtrl.availableVersion : SettingsCtrl.osVersion

    readonly property color ink: FinnTheme.dark ? "white" : "black"
    readonly property color paper: FinnTheme.dark ? "black" : "white"
    readonly property color secondary: FinnTheme.withAlpha(ink, 0.62)
    Rectangle { anchors.fill: parent; color: root.paper }

    Column {
        id: contentCol
        width: Math.min(root.width - 40, 650)
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: 10

        Item {
            width: parent.width
            height: Math.max(stack.implicitHeight + 112, root.compact ? 245 : root.viewportHeight)
            Behavior on height {
                enabled: !FinnTheme.reducedMotion && root.active
                NumberAnimation { duration: FinnTheme.motionSurfaceOpen; easing.type: Easing.OutCubic }
            }
            Column {
                id: stack
                width: parent.width
                anchors.centerIn: parent
                anchors.verticalCenterOffset: 12
                spacing: 8

                FinnHeroCard {
                    width: parent.width
                    height: 24
                    wordmarkOnly: true
                    productName: SettingsCtrl.osName
                    editionName: root.version
                    property real glow: 1
                    opacity: root.animated ? glow : 1
                    SequentialAnimation on glow {
                        running: root.animated
                        loops: Animation.Infinite
                        NumberAnimation { to: 0.62; duration: 1100; easing.type: Easing.InOutSine }
                        NumberAnimation { to: 1; duration: 1100; easing.type: Easing.InOutSine }
                    }
                }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: root.offer && !root.busy
                        ? [qsTranslate("FinnOS", "Update available"), SettingsCtrl.updateDownloadSize,
                           SettingsCtrl.updateIsDelta ? qsTranslate("FinnOS", "Delta update") : ""].filter(Boolean).join(" · ")
                        : SettingsCtrl.updateStatus || qsTranslate("FinnOS", "Not checked yet")
                    color: root.secondary
                    textFormat: Text.PlainText
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    wrapMode: Text.Wrap
                }
                Item { width: 1; height: root.compact ? 4 : 20 }
                FinnButton {
                    anchors.horizontalCenter: parent.horizontalCenter
                    variant: "monochrome"
                    radius: height / 2
                    implicitHeight: root.tvMode ? 44 : 32
                    width: Math.max(144, implicitWidth + 16)
                    enabled: !root.busy
                    tvMode: root.tvMode
                    text: SettingsCtrl.updateApplying ? qsTranslate("FinnOS", "Installing...")
                        : SettingsCtrl.updateChecking ? qsTranslate("FinnOS", "Checking…")
                        : root.offer ? qsTranslate("FinnOS", "Download & install")
                        : qsTranslate("FinnOS", "Check for updates")
                    onClicked: {
                        if (!root.offer) SettingsCtrl.checkForUpdates()
                        else if (SettingsCtrl.sudoPasswordRequired) root.installDrawerOpen = !root.installDrawerOpen
                        else SettingsCtrl.applyUpdate("")
                    }
                }
            }
        }
        Item {
            id: installDrawerWrap
            width: parent.width
            clip: true
            visible: implicitHeight > 0
            implicitHeight: (SettingsCtrl.updateAvailable && SettingsCtrl.sudoPasswordRequired && root.installDrawerOpen)
                ? installDrawerCard.implicitHeight
                : 0
            opacity: implicitHeight > 2 ? 1.0 : 0.0

            Behavior on implicitHeight {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
            }
            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
            }

            FinnSquircle {
                id: installDrawerCard
                width: parent.width
                implicitHeight: installDrawerCol.implicitHeight
                height: implicitHeight
                radius: 8
                color: root.paper
                borderColor: FinnTheme.withAlpha(root.ink, 0.28)
                borderWidth: 0.75
                specularRim: false

                Column {
                    id: installDrawerCol
                    width: parent.width
                    spacing: 0

                    Item {
                        width: parent.width
                        height: 40

                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            SectionIconBadge {
                                iconName: "lock"
                                badgeTint: root.ink
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: qsTranslate("FinnOS", "Authorize installation")
                                color: root.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    Item {
                        width: parent.width
                        height: 36

                        Text {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Admin password")
                            color: root.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        TextInput {
                            id: updAdminPw
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(240, parent.width * 0.52)
                            horizontalAlignment: TextInput.AlignRight
                            echoMode: TextInput.Password
                            color: root.ink
                            selectByMouse: true
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            clip: true
            visible: implicitHeight > 0
                            onAccepted: confirmInstallBtn.clicked()

                            Text {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Required to write inactive A/B slot")
                                color: root.secondary
                                font: parent.font
                                visible: parent.text.length === 0
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    Item {
                        width: parent.width
                        height: 38

                        Text {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.passwordWarning
                                ? "Enter your administrator password above"
                                : "Stages FinnOS " + SettingsCtrl.availableVersion + " to inactive slot"
                            color: root.passwordWarning ? root.ink : root.secondary
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }

                        FinnButton {
                            id: confirmInstallBtn
                            anchors.right: parent.right
                            anchors.rightMargin: 10
                            anchors.verticalCenter: parent.verticalCenter
                            text: SettingsCtrl.updateApplying ? qsTranslate("FinnOS", "Installing...") : qsTranslate("FinnOS", "Confirm & install")
                            variant: "monochrome"
                            implicitHeight: 24
                            enabled: !root.busy && root.offer
                            onClicked: {
                                if (updAdminPw.text.length === 0) {
                                    root.passwordWarning = true
                                } else {
                                    root.passwordWarning = false
                                    SettingsCtrl.applyUpdate(updAdminPw.text)
                                    updAdminPw.text = ""
                                }
                            }
                        }
                    }
                }
            }
        }
        Repeater {
            model: SettingsCtrl.updateSections
            delegate: Row {
                width: contentCol.width
                spacing: 12
                readonly property var section: modelData
                FinnIcon {
                    id: sectionIcon
                    name: section.icon || "settings-app"
                    monochrome: false
                    size: 32
                }
                Column {
                    width: parent.width - sectionIcon.width - parent.spacing
                    spacing: 5
                    Text {
                        width: parent.width
                        text: section.title
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.DemiBold
                        color: root.ink
                    }
                    Repeater {
                        model: section.items
                        Text {
                            width: parent.width
                            text: modelData
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            color: root.secondary
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                    }
                    Item { width: 1; height: 2 }
                    FinnDivider { width: parent.width }
                }
            }
        }
        Column {
            width: parent.width
            visible: root.detailsOpen
            InfoIconRow {
                iconName: "info"
                label: qsTranslate("FinnOS", "Installed")
                value: SettingsCtrl.osName + " " + SettingsCtrl.osVersion
            }
            InfoIconRow {
                iconName: "compass"
                label: qsTranslate("FinnOS", "Release channel")
                value: SettingsCtrl.updateChannel || qsTranslate("FinnOS", "Unavailable")
            }
            InfoIconRow {
                iconName: "refresh"
                label: qsTranslate("FinnOS", "Last checked")
                value: SettingsCtrl.updateLastCheck || qsTranslate("FinnOS", "Not checked yet")
                showDivider: false
            }
            InfoIconRow {
                iconName: "layers"
                label: qsTranslate("FinnOS", "Kernel")
                value: SettingsCtrl.kernelVersion || qsTranslate("FinnOS", "Unavailable")
                showDivider: true
            }
            InfoIconRow {
                iconName: "layers"
                label: qsTranslate("FinnOS", "Architecture")
                value: SettingsCtrl.architecture || qsTranslate("FinnOS", "Unavailable")
                showDivider: true
            }
            InfoIconRow {
                iconName: "lock"
                label: qsTranslate("FinnOS", "Ed25519 signing key")
                value: SettingsCtrl.updateKeyProvisioned ? qsTranslate("FinnOS", "Provisioned") : qsTranslate("FinnOS", "Not provisioned")
                showDivider: true
            }
            InfoIconRow {
                iconName: "hard-drive"
                label: qsTranslate("FinnOS", "Partition layout")
                value: SettingsCtrl.updateLayout || qsTranslate("FinnOS", "Unavailable")
                showDivider: true
            }
            InfoIconRow {
                iconName: "layers"
                label: qsTranslate("FinnOS", "Active slot")
                value: SettingsCtrl.updateActiveSlot || qsTranslate("FinnOS", "Unavailable")
                showDivider: false
            }
        }
        Text {
            visible: root.detailsOpen && text.length > 0
            width: parent.width
            text: SettingsCtrl.updateDetail
            textFormat: Text.PlainText
            color: root.secondary
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            wrapMode: Text.Wrap
        }
    }
    Row {
        x: 10
        y: 6
        spacing: 4
        FinnIconButton {
            iconName: "chevron-left"
            iconColor: root.ink
            Accessible.name: qsTranslate("FinnOS", "About this device")
            onClicked: root.backRequested()
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTranslate("FinnOS", "Software Update")
            color: root.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 15
        }
        FinnIconButton {
            iconName: "info"
            iconColor: root.ink
            Accessible.name: qsTranslate("FinnOS", "Details")
            onClicked: root.detailsOpen = !root.detailsOpen
        }
    }
}
