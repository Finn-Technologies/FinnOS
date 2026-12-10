import QtQuick
import FinnUI 1.0

// FinnOS System Settings (adaptive Desktop / Tablet / Mobile / TV).
//
// One settings surface: a page header, then sections. A section is a small
// label above a single 8 px card; a row is a 14 px title with an optional
// 12 px subtitle and a trailing control. The vocabulary is shared with the
// Users page (AccountsPage.qml), so every page reads at the 800 x 540 window.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 800
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: qsTranslate("FinnOS", "Settings")
    property bool aboutUpdateOpen: InitialPage === "updates"
    // The page names its own task in the content header. The window chrome
    // stays "Settings" so the two lines never say the same thing twice.
    pageTitle: ""
    activeNavId: (InitialPage && InitialPage.length > 0 && InitialPage !== "updates") ? InitialPage : "about"
    mobileDetailOpen: InitialPage && InitialPage.length > 0 && InitialPage !== "about"

    // The page fills a full-width Flickable, so every page owns its inset.
    readonly property int pageInset: 16

    function openEmbeddedUpdates() {
        win.activeNavId = "about"
        win.aboutUpdateOpen = true
        mainFlick.contentY = 0
        if (win.isMobile) win.mobileDetailOpen = true
    }

    onNavSelected: (id) => {
        win.aboutUpdateOpen = false
        mainFlick.contentY = 0
    }

    readonly property color groupBg: FinnTheme.tile
    readonly property color groupBorder: FinnTheme.hair

    showSidebarSectionDividers: true

    navItems: {
        var items = []
        if (SettingsCtrl.wifiAvailable) {
            items.push({ id: "wifi", label: qsTranslate("FinnOS", "Wi-Fi"), icon: "wifi", badgeColor: "#007BFF", section: "network" })
        }
        if (SettingsCtrl.bluetoothAvailable) {
            items.push({ id: "bluetooth", label: qsTranslate("FinnOS", "Bluetooth"), icon: "bluetooth", badgeColor: "#007BFF", section: "network" })
        }
        items.push({
            id: "network",
            label: (SettingsCtrl.wiredConnected && !SettingsCtrl.wifiAvailable) ? qsTranslate("FinnOS", "Ethernet") : qsTranslate("FinnOS", "Network"),
            icon: (SettingsCtrl.wiredConnected && !SettingsCtrl.wifiAvailable) ? "ethernet" : "globe",
            badgeColor: "#007BFF",
            section: "network"
        })
        items.push({ id: "general", label: qsTranslate("FinnOS", "General"), icon: "cog", badgeColor: "#AEAEAE", section: "system" })
        items.push({ id: "language", label: qsTranslate("FinnOS", "Language & Keyboard"), icon: "language-skill", badgeColor: "#5856D6", section: "system" })
        items.push({ id: "mouse", label: qsTranslate("FinnOS", "Mouse & Touchpad"), icon: "mouse", badgeColor: "#8E8E93", section: "system" })
        items.push({ id: "users", label: qsTranslate("FinnOS", "Users"), icon: "user", useAvatar: true, section: "system" })
        items.push({ id: "appearance", label: qsTranslate("FinnOS", "Appearance"), icon: "swatch-book", badgeColor: "#000000", section: "system" })
        items.push({ id: "displays", label: qsTranslate("FinnOS", "Display"), icon: "sun-dim", badgeColor: "#007BFF", section: "system" })
        items.push({ id: "sound", label: qsTranslate("FinnOS", "Sound"), icon: SettingsCtrl.volumeIcon, badgeColor: "#FF0000", section: "system" })
        items.push({ id: "power", label: qsTranslate("FinnOS", "Power"), icon: SettingsCtrl.batteryIcon, badgeColor: "#22C55E", section: "system" })
        items.push({ id: "about", label: qsTranslate("FinnOS", "About"), icon: "info", badgeColor: "#007BFF", section: "info" })
        return items
    }

    Connections {
        target: SettingsCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
        function onHardwareChanged() {
            if (win.activeNavId === "bluetooth" && !SettingsCtrl.bluetoothAvailable) {
                win.activeNavId = "network"
            } else if (win.activeNavId === "wifi" && !SettingsCtrl.wifiAvailable) {
                win.activeNavId = "network"
            }
        }
    }

    Flickable {
        id: mainFlick
        anchors.fill: parent
        contentWidth: width
        contentHeight: pageStack.implicitHeight + 24
        clip: true
        boundsBehavior: Flickable.DragOverBounds

        Item {
            id: pageStack
            width: parent.width
            implicitHeight: {
                if (win.activeNavId === "about") return aboutPane.implicitHeight
                if (win.activeNavId === "sound") return soundCol.implicitHeight
                if (win.activeNavId === "mouse") return mouseCol.implicitHeight
                if (win.activeNavId === "power") return powerCol.implicitHeight
                if (win.activeNavId === "appearance") return appearanceCol.implicitHeight
                if (win.activeNavId === "displays") return displaysCol.implicitHeight
                if (win.activeNavId === "wifi") return wifiCol.implicitHeight
                if (win.activeNavId === "network") return networkCol.implicitHeight
                if (win.activeNavId === "bluetooth") return btCol.implicitHeight
                if (win.activeNavId === "users") return usersCol.implicitHeight
                if (win.activeNavId === "language" || win.activeNavId === "keyboard") return languageCol.implicitHeight
                if (win.activeNavId === "privacy" || win.activeNavId === "general") return generalCol.implicitHeight
                return compatCol.implicitHeight
            }

            // ================================================================
            // 1. ABOUT PAGE (bento overview + embedded Software Update view)
            // ================================================================
            Item {
                id: aboutPane
                visible: win.activeNavId === "about"
                width: parent.width
                implicitHeight: win.aboutUpdateOpen ? embeddedUpdatePage.implicitHeight : aboutCol.implicitHeight

                Column {
                    id: aboutCol
                    x: win.pageInset
                    width: parent.width - 2 * win.pageInset
                    spacing: 12
                    opacity: win.aboutUpdateOpen ? 0.0 : 1.0
                    visible: opacity > 0.01
                    enabled: !win.aboutUpdateOpen

                    Behavior on opacity {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
                    }

                    transform: Translate {
                        y: (FinnTheme.reducedMotion || !win.aboutUpdateOpen) ? 0 : -10
                        Behavior on y {
                            enabled: !FinnTheme.reducedMotion
                            NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
                        }
                    }

                    SettingsPageHeader {
                        title: qsTranslate("FinnOS", "About this device")
                        description: qsTranslate("FinnOS", "System information and software updates.")
                    }

                    Grid {
                        width: parent.width
                        columns: (win.isMobile || pageStack.width < 480) ? 1 : 2
                        columnSpacing: 12
                        rowSpacing: 12
                        readonly property real colW: columns === 1 ? width : (width - 12) / 2

                        FinnHeroCard {
                            width: parent.colW
                            height: win.isTv ? 186 : 140
                            productName: SettingsCtrl.osName
                            editionName: SettingsCtrl.osVersion
                            clickable: true
                            footerAccent: SettingsCtrl.updateAvailable || SettingsCtrl.updateStaged
                            footerText: SettingsCtrl.updateChecking
                                ? qsTranslate("FinnOS", "Checking for updates...")
                                : (SettingsCtrl.updateStaged
                                    ? qsTranslate("FinnOS", "Restart to finish update")
                                    : (SettingsCtrl.updateAvailable && SettingsCtrl.availableVersion.length > 0
                                        ? qsTranslate("FinnOS", "Update available · %1").arg(SettingsCtrl.availableVersion)
                                        : qsTranslate("FinnOS", "Software Update")))
                            onClicked: win.openEmbeddedUpdates()
                        }

                        Column {
                            width: parent.colW
                            spacing: 12

                            FinnStatCard {
                                width: parent.width
                                height: win.isTv ? 88 : 72
                                label: "RAM"
                                primaryValue: SettingsCtrl.memoryPrimary
                                mutedSuffix: SettingsCtrl.memorySuffix
                                tvMode: win.isTv
                            }

                            FinnStatCard {
                                width: parent.width
                                height: win.isTv ? 88 : 72
                                label: qsTranslate("FinnOS", "Storage")
                                primaryValue: SettingsCtrl.storagePrimary
                                mutedSuffix: SettingsCtrl.storageSuffix
                                tvMode: win.isTv
                            }
                        }
                    }

                    Grid {
                        width: parent.width
                        columns: (win.isMobile || pageStack.width < 480) ? 1 : 2
                        columnSpacing: 12
                        rowSpacing: 12
                        readonly property real cardW: columns === 1 ? width : (width - 12) / 2

                        FinnStatCard {
                            width: parent.cardW
                            height: win.isTv ? 88 : 72
                            label: "CPU"
                            primaryValue: SettingsCtrl.processorPrimary
                            mutedSuffix: SettingsCtrl.processorSuffix
                            tvMode: win.isTv
                        }

                        FinnStatCard {
                            width: parent.cardW
                            height: win.isTv ? 88 : 72
                            label: "GPU"
                            primaryValue: SettingsCtrl.graphicsPrimary
                            mutedSuffix: SettingsCtrl.graphicsSuffix
                            tvMode: win.isTv
                        }
                    }
                }

                UpdatePage {
                    id: embeddedUpdatePage
                    width: parent.width
                    active: win.activeNavId === "about" && win.aboutUpdateOpen
                    showBackBar: true
                    tvMode: win.isTv
                    groupBg: win.groupBg
                    groupBorder: win.groupBorder
                    opacity: win.aboutUpdateOpen ? 1.0 : 0.0
                    visible: opacity > 0.01
                    enabled: win.aboutUpdateOpen

                    Behavior on opacity {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
                    }

                    transform: Translate {
                        y: (FinnTheme.reducedMotion || win.aboutUpdateOpen) ? 0 : 16
                        Behavior on y {
                            enabled: !FinnTheme.reducedMotion
                            NumberAnimation { duration: 260; easing.type: Easing.OutCubic }
                        }
                    }

                    onBackRequested: {
                        win.aboutUpdateOpen = false
                        mainFlick.contentY = 0
                    }
                }
            }

            // ================================================================
            // 2. SOUND PAGE (PipeWire output, alerts, interface sounds)
            // ================================================================
            Column {
                id: soundCol
                visible: win.activeNavId === "sound"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Sound")
                    description: qsTranslate("FinnOS", "Output, alerts, and interface sounds.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Output")

                    // A slider row keeps a custom body: the title stays on the
                    // left and the mute, slider and value share one trailing row.
                    Item {
                        width: parent.width
                        height: 56

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Output volume")
                            color: SettingsCtrl.audioAvailable ? FinnTheme.ink : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: Math.max(80, parent.width - volumeRow.width - 42)
                        }

                        Row {
                            id: volumeRow
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            FinnIconButton {
                                iconName: SettingsCtrl.volumeIcon
                                buttonSize: 24
                                iconSize: 16
                                radius: FinnTheme.radiusSm
                                enabled: SettingsCtrl.audioAvailable
                                iconColor: SettingsCtrl.audioMuted ? FinnTheme.danger : FinnTheme.ink
                                anchors.verticalCenter: parent.verticalCenter
                                Accessible.name: qsTranslate("FinnOS", "Mute")
                                onClicked: SettingsCtrl.setAudioMuted(!SettingsCtrl.audioMuted)
                            }

                            FinnSlider {
                                width: 150
                                height: 18
                                mode: "compact"
                                enabled: SettingsCtrl.audioAvailable
                                value: (SettingsCtrl.audioAvailable && !SettingsCtrl.audioMuted) ? SettingsCtrl.outputVolume : 0.0
                                onMoved: (v) => SettingsCtrl.setOutputVolume(v)
                                anchors.verticalCenter: parent.verticalCenter
                                Accessible.name: qsTranslate("FinnOS", "Output volume")
                            }

                            Text {
                                width: 44
                                horizontalAlignment: Text.AlignRight
                                text: !SettingsCtrl.audioAvailable
                                    ? "—"
                                    : (SettingsCtrl.audioMuted ? qsTranslate("FinnOS", "Muted") : Math.round(SettingsCtrl.outputVolume * 100) + "%")
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Output device")
                        showDivider: SettingsCtrl.audioSinks.length > 1

                        Text {
                            width: Math.min(260, soundCol.width * 0.55)
                            horizontalAlignment: Text.AlignRight
                            elide: Text.ElideRight
                            text: SettingsCtrl.audioDeviceName
                            color: SettingsCtrl.audioAvailable ? FinnTheme.dim : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    // Additional PipeWire sinks when more than one output exists.
                    Repeater {
                        model: SettingsCtrl.audioSinks.length > 1 ? SettingsCtrl.audioSinks : []
                        delegate: Item {
                            readonly property bool isLast: index === SettingsCtrl.audioSinks.length - 1
                            width: parent.width
                            height: 44

                            FinnSquircle {
                                visible: sinkMa.containsMouse
                                anchors.fill: parent
                                radius: 0
                                bottomLeftRadius: isLast ? FinnTheme.radiusMd : 0
                                bottomRightRadius: isLast ? FinnTheme.radiusMd : 0
                                borderWidth: 0
                                specularRim: false
                                color: FinnTheme.surfaceHover
                            }

                            Rectangle {
                                x: 14
                                width: 8
                                height: 8
                                radius: 4
                                color: modelData.isDefault ? FinnTheme.accent : FinnTheme.mute
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                anchors.left: parent.left
                                anchors.leftMargin: 32
                                anchors.right: parent.right
                                anchors.rightMargin: 70
                                anchors.verticalCenter: parent.verticalCenter
                                text: modelData.name
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                elide: Text.ElideRight
                            }

                            Text {
                                visible: modelData.isDefault
                                anchors.right: parent.right
                                anchors.rightMargin: 14
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Active")
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                            }

                            MouseArea {
                                id: sinkMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: SettingsCtrl.setDefaultAudioSink(modelData.id)
                            }

                            Rectangle {
                                visible: !isLast
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.bottom: parent.bottom
                                height: 1
                                color: FinnTheme.hair
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Alerts")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Alert sound")

                        Item {
                            width: 74
                            height: 24
                            anchors.verticalCenter: parent.verticalCenter

                            Row {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 6
                                Text {
                                    text: SettingsCtrl.alertSound
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                FinnIcon {
                                    name: "chevrons-up-down"
                                    size: 14
                                    tint: FinnTheme.ink
                                    opacity: 0.75
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    var choices = SettingsCtrl.alertSoundChoices
                                    var idx = choices.indexOf(SettingsCtrl.alertSound)
                                    SettingsCtrl.alertSound = choices[(idx + 1) % choices.length]
                                }
                            }
                        }

                        FinnIconButton {
                            iconName: "play"
                            buttonSize: 20
                            iconSize: 13
                            radius: FinnTheme.radiusSm
                            iconColor: FinnTheme.withAlpha(FinnTheme.ink, 0.55)
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.name: qsTranslate("FinnOS", "Play alert sound")
                            onClicked: SettingsCtrl.previewAlertSound()
                        }
                    }

                    Item {
                        width: parent.width
                        height: 56

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Alert volume")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            width: Math.max(80, parent.width - alertVolumeRow.width - 42)
                            elide: Text.ElideRight
                        }

                        Row {
                            id: alertVolumeRow
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            FinnIcon {
                                name: "volume-min"
                                size: 16
                                tint: FinnTheme.withAlpha(FinnTheme.ink, 0.50)
                                anchors.verticalCenter: parent.verticalCenter
                            }
                            FinnSlider {
                                width: 150
                                height: 18
                                mode: "compact"
                                value: SettingsCtrl.alertVolume
                                onMoved: (v) => SettingsCtrl.alertVolume = v
                                anchors.verticalCenter: parent.verticalCenter
                                Accessible.name: qsTranslate("FinnOS", "Alert volume")
                            }
                            FinnIcon {
                                name: "volume-max"
                                size: 16
                                tint: FinnTheme.withAlpha(FinnTheme.ink, 0.50)
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Interface sounds")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Play sound on startup")
                        FinnToggle {
                            checked: SettingsCtrl.startupSound
                            onToggled: (v) => SettingsCtrl.startupSound = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Play sound on startup")
                            Accessible.checked: checked
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Play UI sound effects")
                        FinnToggle {
                            checked: SettingsCtrl.uiSounds
                            onToggled: (v) => SettingsCtrl.uiSounds = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Play UI sound effects")
                            Accessible.checked: checked
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Play feedback when volume is changed")
                        showDivider: false
                        FinnToggle {
                            checked: SettingsCtrl.volumeFeedback
                            onToggled: (v) => SettingsCtrl.volumeFeedback = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Play feedback when volume is changed")
                            Accessible.checked: checked
                        }
                    }
                }
            }

            // ================================================================
            // 2b. MOUSE & TOUCHPAD PAGE
            // ================================================================
            Column {
                id: mouseCol
                visible: win.activeNavId === "mouse"
                width: parent.width
                spacing: 12

                function speedToSlider(speed) {
                    if (speed <= 1.0)
                        return 0.5 * Math.log(speed / 0.25) / Math.log(4.0)
                    return 0.5 + 0.5 * Math.log(speed) / Math.log(3.0)
                }
                function sliderToSpeed(value) {
                    if (value <= 0.5)
                        return 0.25 * Math.pow(4.0, value / 0.5)
                    return Math.pow(3.0, (value - 0.5) / 0.5)
                }

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Mouse & Touchpad")
                    description: qsTranslate("FinnOS", "Pointer speed, scrolling, and natural direction.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Pointer")
                    SettingsRow {
                        title: qsTranslate("FinnOS", "Pointer speed")
                        showDivider: false
                        Row {
                            spacing: 10
                            anchors.verticalCenter: parent.verticalCenter
                            FinnSlider {
                                width: 150
                                height: 18
                                mode: "compact"
                                value: mouseCol.speedToSlider(SettingsCtrl.pointerSpeed)
                                onMoved: (v) => SettingsCtrl.pointerSpeed = mouseCol.sliderToSpeed(v)
                                Accessible.role: Accessible.Slider
                                Accessible.name: qsTranslate("FinnOS", "Pointer speed")
                            }
                            Text {
                                width: 38
                                horizontalAlignment: Text.AlignRight
                                text: Math.round(SettingsCtrl.pointerSpeed * 100) + "%"
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Scrolling")
                    SettingsRow {
                        title: qsTranslate("FinnOS", "Scroll speed")
                        Row {
                            spacing: 10
                            anchors.verticalCenter: parent.verticalCenter
                            FinnSlider {
                                width: 150
                                height: 18
                                mode: "compact"
                                value: mouseCol.speedToSlider(SettingsCtrl.scrollSpeed)
                                onMoved: (v) => SettingsCtrl.scrollSpeed = mouseCol.sliderToSpeed(v)
                                Accessible.role: Accessible.Slider
                                Accessible.name: qsTranslate("FinnOS", "Scroll speed")
                            }
                            Text {
                                width: 38
                                horizontalAlignment: Text.AlignRight
                                text: Math.round(SettingsCtrl.scrollSpeed * 100) + "%"
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                    SettingsRow {
                        title: qsTranslate("FinnOS", "Natural scrolling")
                        subtitle: qsTranslate("FinnOS", "Content moves in the same direction as your fingers.")
                        showDivider: false
                        FinnToggle {
                            checked: SettingsCtrl.naturalScroll
                            onToggled: (v) => SettingsCtrl.naturalScroll = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Natural scrolling")
                            Accessible.description: qsTranslate("FinnOS", "Content moves in the same direction as your fingers.")
                            Accessible.checked: SettingsCtrl.naturalScroll
                        }
                    }
                }
            }

            // ================================================================
            // 3. POWER PAGE
            // ================================================================
            Column {
                id: powerCol
                visible: win.activeNavId === "power"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Power")
                    description: qsTranslate("FinnOS", "Battery and power source.")
                }

                Grid {
                    width: parent.width
                    columns: (win.isMobile || pageStack.width < 480) ? 1 : 2
                    columnSpacing: 12
                    rowSpacing: 12
                    readonly property real cardW: columns === 1 ? width : (width - 12) / 2

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 72
                        label: SettingsCtrl.batteryAvailable ? qsTranslate("FinnOS", "Battery level") : qsTranslate("FinnOS", "Power source")
                        primaryValue: SettingsCtrl.batteryAvailable
                            ? qsTranslate("FinnOS", "%1%").arg(SettingsCtrl.batteryPercent)
                            : qsTranslate("FinnOS", "Plugged in")
                        mutedSuffix: SettingsCtrl.batteryAvailable
                            ? SettingsCtrl.batteryState
                            : qsTranslate("FinnOS", "AC Power")
                        tvMode: win.isTv
                    }

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 72
                        label: qsTranslate("FinnOS", "Status")
                        primaryValue: SettingsCtrl.batteryAvailable
                            ? (SettingsCtrl.batteryCharging ? qsTranslate("FinnOS", "Charging") : (SettingsCtrl.batteryDischarging ? qsTranslate("FinnOS", "Discharging") : SettingsCtrl.batteryState))
                            : qsTranslate("FinnOS", "No battery")
                        mutedSuffix: SettingsCtrl.batteryAvailable ? "" : qsTranslate("FinnOS", "Running on wall power")
                        tvMode: win.isTv
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Power source")

                    Item {
                        width: parent.width
                        height: 48

                        FinnIcon {
                            name: SettingsCtrl.batteryIcon
                            size: 16
                            x: 14
                            anchors.verticalCenter: parent.verticalCenter
                            tint: (SettingsCtrl.batteryAvailable && !SettingsCtrl.batteryCharging && SettingsCtrl.batteryPercent <= 15)
                                ? FinnTheme.danger
                                : FinnTheme.dim
                        }

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 40
                            anchors.right: refreshButton.left
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: SettingsCtrl.batteryText
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            elide: Text.ElideRight
                        }

                        FinnButton {
                            id: refreshButton
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Refresh")
                            implicitHeight: 28
                            onClicked: SettingsCtrl.refreshHardware()
                        }
                    }
                }
            }

            // ================================================================
            // 4. APPEARANCE PAGE (theme, accent colour, wallpaper)
            // ================================================================
            Column {
                id: appearanceCol
                visible: win.activeNavId === "appearance"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                property string previewTarget: "desktop"   // "desktop" | "lock"
                property bool photoPickerOpen: false
                property string photoPickerDir: ""
                property var photoPickerEntries: []

                function openPhotoPicker(startDir) {
                    var places = SettingsCtrl.photoPickerPlaces()
                    var dir = startDir && startDir.length > 0
                        ? startDir
                        : (places.length > 0 ? places[0].path : "")
                    photoPickerDir = dir
                    photoPickerEntries = SettingsCtrl.listPhotoPickerDir(dir)
                    photoPickerOpen = true
                }

                function navigatePhotoPicker(dir) {
                    photoPickerDir = dir
                    photoPickerEntries = SettingsCtrl.listPhotoPickerDir(dir)
                }

                function applyWallpaperItem(path) {
                    if (previewTarget === "lock" && !SettingsCtrl.lockMatchesDesktop) {
                        SettingsCtrl.applyLockWallpaper(path)
                    } else if (SettingsCtrl.lockMatchesDesktop) {
                        SettingsCtrl.applyBothWallpapers(path)
                    } else {
                        SettingsCtrl.applyWallpaper(path)
                    }
                }

                readonly property var systemWallpapers: {
                    var list = SettingsCtrl.availableWallpapers
                    var out = []
                    for (var i = 0; i < list.length; ++i) {
                        if (list[i].source === "system") out.push(list[i])
                    }
                    return out
                }

                readonly property var userPhotos: {
                    var list = SettingsCtrl.availableWallpapers
                    var out = []
                    for (var i = 0; i < list.length; ++i) {
                        if (list[i].source !== "system") out.push(list[i])
                    }
                    return out
                }

                readonly property string activeWallpaperPath:
                    (previewTarget === "lock" && !SettingsCtrl.lockMatchesDesktop)
                        ? SettingsCtrl.effectiveLockWallpaperPath
                        : SettingsCtrl.effectiveWallpaperPath

                readonly property string activeWallpaperName: {
                    var targetPath = activeWallpaperPath
                    var list = SettingsCtrl.availableWallpapers
                    for (var i = 0; i < list.length; ++i) {
                        if (list[i].path === targetPath) return list[i].name
                    }
                    return targetPath.length > 0 ? targetPath.split("/").pop() : qsTranslate("FinnOS", "FinnOS Default")
                }

                readonly property var accentPresets: [
                    { name: "Blue",     hex: "#007BFF" },
                    { name: "Purple",   hex: "#A855F7" },
                    { name: "Pink",     hex: "#EC4899" },
                    { name: "Red",      hex: "#EF4444" },
                    { name: "Orange",   hex: "#F97316" },
                    { name: "Yellow",   hex: "#EAB308" },
                    { name: "Green",    hex: "#22C55E" },
                    { name: "Graphite", hex: "#6B7280" }
                ]

                readonly property string currentAccentName: {
                    for (var i = 0; i < accentPresets.length; ++i) {
                        if (accentPresets[i].hex.toUpperCase() === FinnTheme.accent.toString().toUpperCase()) {
                            return qsTranslate("FinnOS", accentPresets[i].name)
                        }
                    }
                    return ""
                }

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Appearance")
                    description: qsTranslate("FinnOS", "Theme, accent colour, and wallpaper.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Theme")

                    // The light/dark previews are images of a state, so this
                    // row carries a custom body rather than a trailing control.
                    Item {
                        width: parent.width
                        height: 92

                        Column {
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: themeRow.left
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 2

                            Text {
                                text: qsTranslate("FinnOS", "Appearance")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                elide: Text.ElideRight
                                width: parent.width
                            }

                            Text {
                                text: FinnTheme.dark ? qsTranslate("FinnOS", "Dark") : qsTranslate("FinnOS", "Light")
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                elide: Text.ElideRight
                                width: parent.width
                            }
                        }

                        Row {
                            id: themeRow
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 14

                            Repeater {
                                model: [
                                    { label: qsTranslate("FinnOS", "Light"), isDark: false, topBg: "#DCEBFA", botBg: "#93C5FD", winBg: "#FFFFFF", barBg: "#F1F5F9" },
                                    { label: qsTranslate("FinnOS", "Dark"),  isDark: true,  topBg: "#0F172A", botBg: "#1E3A8A", winBg: "#1E2430", barBg: "#2B3344" }
                                ]
                                delegate: Column {
                                    spacing: 5
                                    readonly property bool selected: FinnTheme.dark === modelData.isDark

                                    Rectangle {
                                        width: 72
                                        height: 48
                                        radius: 8
                                        color: "transparent"
                                        border.color: selected ? FinnTheme.accent : "transparent"
                                        border.width: 2.5

                                        Rectangle {
                                            anchors.fill: parent
                                            anchors.margins: 3
                                            radius: 5
                                            clip: true
                                            border.color: FinnTheme.dark
                                                ? FinnTheme.withAlpha("#FFFFFF", 0.16)
                                                : FinnTheme.withAlpha("#000000", 0.14)
                                            border.width: 0.5

                                            gradient: Gradient {
                                                GradientStop { position: 0.0; color: modelData.topBg }
                                                GradientStop { position: 1.0; color: modelData.botBg }
                                            }

                                            Rectangle {
                                                anchors.right: parent.right
                                                anchors.bottom: parent.bottom
                                                anchors.rightMargin: -2
                                                anchors.bottomMargin: -2
                                                width: 48
                                                height: 30
                                                radius: 4
                                                color: modelData.winBg
                                                border.color: modelData.isDark
                                                    ? FinnTheme.withAlpha("#FFFFFF", 0.14)
                                                    : FinnTheme.withAlpha("#000000", 0.10)
                                                border.width: 0.5

                                                Rectangle {
                                                    anchors.left: parent.left
                                                    anchors.right: parent.right
                                                    height: 9
                                                    radius: 4
                                                    color: modelData.barBg
                                                }

                                                Row {
                                                    x: 6
                                                    y: 16
                                                    spacing: 4
                                                    Rectangle { width: 6; height: 6; radius: 3; color: "#FF5F57" }
                                                    Rectangle { width: 6; height: 6; radius: 3; color: "#FEBC2E" }
                                                    Rectangle { width: 6; height: 6; radius: 3; color: "#28C840" }
                                                }
                                            }

                                            Rectangle {
                                                x: 5
                                                y: 6
                                                width: 24
                                                height: 7
                                                radius: 3.5
                                                color: FinnTheme.accent
                                            }
                                        }

                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: FinnTheme.dark = modelData.isDark
                                        }
                                    }

                                    Text {
                                        anchors.horizontalCenter: parent.horizontalCenter
                                        text: modelData.label
                                        color: selected ? FinnTheme.ink : FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: selected ? Font.Medium : Font.Normal
                                    }
                                }
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Color")
                        subtitle: appearanceCol.currentAccentName
                        showDivider: false

                        Row {
                            spacing: 10
                            anchors.verticalCenter: parent.verticalCenter

                            Repeater {
                                model: appearanceCol.accentPresets
                                delegate: Rectangle {
                                    width: 22
                                    height: 22
                                    radius: 11
                                    color: modelData.hex
                                    border.color: isCurrent
                                        ? (FinnTheme.dark ? "#FFFFFF" : "#111827")
                                        : FinnTheme.withAlpha("#000000", 0.18)
                                    border.width: isCurrent ? 2 : 1

                                    readonly property bool isCurrent:
                                        FinnTheme.accent.toString().toUpperCase() === modelData.hex.toUpperCase()

                                    Rectangle {
                                        visible: isCurrent
                                        anchors.centerIn: parent
                                        width: 7
                                        height: 7
                                        radius: 3.5
                                        color: "#FFFFFF"
                                    }

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        Accessible.name: qsTranslate("FinnOS", modelData.name)
                                        onClicked: {
                                            FinnTheme.accent = modelData.hex
                                            win.showToast(qsTranslate("FinnOS", "Accent color set to %1").arg(qsTranslate("FinnOS", modelData.name)), "success")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Wallpaper")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Dim wallpaper in Dark Mode")
                        subtitle: qsTranslate("FinnOS", "The wallpaper follows the appearance of the system.")
                        FinnToggle {
                            checked: FinnTheme.dimWallpaperInDarkMode
                            onToggled: (v) => FinnTheme.dimWallpaperInDarkMode = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Dim wallpaper in Dark Mode")
                            Accessible.checked: checked
                        }
                    }

                    // Live 16:10 preview with the target controls beside it.
                    Item {
                        width: parent.width
                        height: Math.max(wallpaperPreview.height, wallpaperControls.height) + 28

                        Rectangle {
                            id: wallpaperPreview
                            x: 14
                            y: 14
                            width: Math.min(184, Math.round(parent.width * 0.36))
                            height: Math.round(width * 0.625)
                            radius: FinnTheme.radiusMd
                            clip: true
                            color: FinnTheme.dark ? "#0B0E14" : "#E8EEF7"
                            border.color: FinnTheme.hair
                            border.width: 1

                            Image {
                                anchors.fill: parent
                                source: (appearanceCol.previewTarget === "lock" && !SettingsCtrl.lockMatchesDesktop)
                                    ? FinnTheme.lockWallpaperUrl
                                    : FinnTheme.wallpaperUrl
                                fillMode: Image.PreserveAspectCrop
                                smooth: true
                                cache: false
                            }

                            Rectangle {
                                anchors.fill: parent
                                color: FinnTheme.dark && (appearanceCol.previewTarget === "lock"
                                    || FinnTheme.dimWallpaperInDarkMode)
                                    ? FinnTheme.withAlpha("#090B10", 0.45) : "transparent"
                            }
                        }

                        Column {
                            id: wallpaperControls
                            anchors.left: wallpaperPreview.right
                            anchors.leftMargin: 14
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            Item {
                                width: parent.width
                                height: 28

                                Text {
                                    anchors.left: parent.left
                                    anchors.right: targetRow.left
                                    anchors.rightMargin: 8
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: appearanceCol.activeWallpaperName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 14
                                    elide: Text.ElideRight
                                }

                                Row {
                                    id: targetRow
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 4

                                    FinnButton {
                                        text: qsTranslate("FinnOS", "Desktop")
                                        checked: appearanceCol.previewTarget === "desktop"
                                        implicitHeight: 24
                                        implicitWidth: 58
                                        onClicked: appearanceCol.previewTarget = "desktop"
                                    }
                                    FinnButton {
                                        text: qsTranslate("FinnOS", "Lock")
                                        checked: appearanceCol.previewTarget === "lock"
                                        implicitHeight: 24
                                        implicitWidth: 44
                                        onClicked: {
                                            if (SettingsCtrl.lockMatchesDesktop) {
                                                SettingsCtrl.setLockMatchesDesktop(false)
                                            }
                                            appearanceCol.previewTarget = "lock"
                                        }
                                    }
                                }
                            }

                            Item {
                                width: parent.width
                                height: 24

                                Text {
                                    anchors.left: parent.left
                                    anchors.right: lockToggle.left
                                    anchors.rightMargin: 8
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "Show on Lock Screen")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 14
                                    elide: Text.ElideRight
                                }

                                FinnToggle {
                                    id: lockToggle
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    checked: SettingsCtrl.lockMatchesDesktop
                                    onToggled: (v) => {
                                        SettingsCtrl.setLockMatchesDesktop(v)
                                        if (v) appearanceCol.previewTarget = "desktop"
                                    }
                                }
                            }

                            Row {
                                anchors.right: parent.right
                                spacing: 8

                                FinnButton {
                                    visible: SettingsCtrl.wallpaperPath.length > 0 || SettingsCtrl.lockWallpaperPath.length > 0
                                    text: qsTranslate("FinnOS", "Reset to Default")
                                    implicitHeight: 26
                                    onClicked: SettingsCtrl.resetWallpaperToDefault()
                                }

                                FinnButton {
                                    text: qsTranslate("FinnOS", "Add Photo…")
                                    implicitHeight: 26
                                    onClicked: appearanceCol.openPhotoPicker("")
                                }
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    // Built-in FinnOS wallpapers.
                    Item {
                        width: parent.width
                        height: galleryCol.implicitHeight + 28

                        Column {
                            id: galleryCol
                            x: 14
                            y: 14
                            width: parent.width - 28
                            spacing: 10

                        Item {
                            width: parent.width
                            height: 18

                            Text {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: "FinnOS"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "%1 wallpapers").arg(appearanceCol.systemWallpapers.length)
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                            }
                        }

                        Grid {
                            width: parent.width
                            columns: width >= 420 ? 4 : (width >= 300 ? 3 : 2)
                            columnSpacing: 10
                            rowSpacing: 10
                            readonly property real tileW: (width - columnSpacing * (columns - 1)) / columns

                            Repeater {
                                model: appearanceCol.systemWallpapers
                                delegate: Column {
                                    width: parent.tileW
                                    spacing: 5
                                    readonly property bool isSel: appearanceCol.activeWallpaperPath === modelData.path

                                    Rectangle {
                                        width: parent.width
                                        height: Math.round(parent.width * 0.625)
                                        radius: FinnTheme.radiusMd
                                        clip: true
                                        color: FinnTheme.surfaceInput
                                        border.color: isSel ? FinnTheme.accent : FinnTheme.hair
                                        border.width: isSel ? 2 : 1

                                        Image {
                                            anchors.fill: parent
                                            source: modelData.url
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: false
                                        }

                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: appearanceCol.applyWallpaperItem(modelData.path)
                                        }
                                    }

                                    Text {
                                        width: parent.width
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.name
                                        color: isSel ? FinnTheme.ink : FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: isSel ? Font.Medium : Font.Normal
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                        }

                        Item {
                            width: parent.width
                            height: 20

                            Text {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Your Photos")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "%1 in Library & Downloads").arg(appearanceCol.userPhotos.length)
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "Refresh")
                                    color: FinnTheme.accent
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            SettingsCtrl.refreshWallpapers()
                                            win.showToast(qsTranslate("FinnOS", "Refreshed photos from Downloads & Pictures"), "info")
                                        }
                                    }
                                }
                            }
                        }

                        Item {
                            width: parent.width
                            height: photosGrid.implicitHeight

                            DropArea {
                                id: wpDropArea
                                anchors.fill: parent
                                keys: ["text/uri-list"]
                                onDropped: (drop) => {
                                    if (drop.hasUrls && drop.urls.length > 0) {
                                        SettingsCtrl.importWallpaperFile(drop.urls[0].toString(),
                                            (appearanceCol.previewTarget === "lock" && !SettingsCtrl.lockMatchesDesktop) ? "lock" : "both")
                                    }
                                }
                            }

                            Grid {
                                id: photosGrid
                                width: parent.width
                                columns: width >= 420 ? 4 : (width >= 300 ? 3 : 2)
                                columnSpacing: 10
                                rowSpacing: 10
                                readonly property real tileW: (width - columnSpacing * (columns - 1)) / columns

                                Column {
                                    width: photosGrid.tileW
                                    spacing: 5

                                    Rectangle {
                                        width: parent.width
                                        height: Math.round(parent.width * 0.625)
                                        radius: FinnTheme.radiusMd
                                        color: addPhotoMa.containsMouse
                                            ? FinnTheme.surfaceHover
                                            : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.06) : FinnTheme.withAlpha("#000000", 0.045))
                                        border.color: wpDropArea.containsDrag ? FinnTheme.accent : FinnTheme.hair
                                        border.width: wpDropArea.containsDrag ? 2 : 1

                                        Column {
                                            anchors.centerIn: parent
                                            spacing: 5

                                            FinnIcon {
                                                anchors.horizontalCenter: parent.horizontalCenter
                                                name: "image"
                                                size: 22
                                                tint: FinnTheme.mute
                                            }

                                            Text {
                                                anchors.horizontalCenter: parent.horizontalCenter
                                                text: qsTranslate("FinnOS", "Add Photo…")
                                                color: FinnTheme.dim
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 11
                                                font.weight: Font.Medium
                                            }
                                        }

                                        MouseArea {
                                            id: addPhotoMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: appearanceCol.openPhotoPicker("")
                                        }
                                    }

                                    Text {
                                        width: parent.width
                                        horizontalAlignment: Text.AlignHCenter
                                        text: qsTranslate("FinnOS", "Browse…")
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                    }
                                }

                                Repeater {
                                    model: appearanceCol.userPhotos
                                    delegate: Column {
                                        width: photosGrid.tileW
                                        spacing: 5
                                        readonly property bool isSel: appearanceCol.activeWallpaperPath === modelData.path

                                        Rectangle {
                                            width: parent.width
                                            height: Math.round(parent.width * 0.625)
                                            radius: FinnTheme.radiusMd
                                            clip: true
                                            color: FinnTheme.surfaceInput
                                            border.color: isSel ? FinnTheme.accent : FinnTheme.hair
                                            border.width: isSel ? 2 : 1

                                            Image {
                                                anchors.fill: parent
                                                source: modelData.url
                                                fillMode: Image.PreserveAspectCrop
                                                asynchronous: true
                                                cache: false
                                            }

                                            Rectangle {
                                                x: 5
                                                anchors.bottom: parent.bottom
                                                anchors.bottomMargin: 5
                                                height: 16
                                                width: photoSrcLbl.implicitWidth + 10
                                                radius: 8
                                                color: FinnTheme.withAlpha("#0B0E14", 0.58)
                                                Text {
                                                    id: photoSrcLbl
                                                    anchors.centerIn: parent
                                                    text: modelData.sourceLabel
                                                    color: "#FFFFFF"
                                                    font.family: FinnTheme.fontFamily
                                                    font.pixelSize: 10
                                                }
                                            }

                                            MouseArea {
                                                id: photoTileMa
                                                anchors.fill: parent
                                                hoverEnabled: true
                                                cursorShape: Qt.PointingHandCursor
                                                onClicked: appearanceCol.applyWallpaperItem(modelData.path)
                                            }

                                            Rectangle {
                                                visible: modelData.removable && (photoTileMa.containsMouse || removePhotoMa.containsMouse)
                                                anchors.top: parent.top
                                                anchors.right: parent.right
                                                anchors.margins: 5
                                                width: 18
                                                height: 18
                                                radius: 9
                                                color: FinnTheme.withAlpha("#0B0E14", 0.72)

                                                FinnIcon {
                                                    anchors.centerIn: parent
                                                    name: "x"
                                                    size: 10
                                                    tint: FinnTheme.fill
                                                }

                                                MouseArea {
                                                    id: removePhotoMa
                                                    anchors.fill: parent
                                                    hoverEnabled: true
                                                    cursorShape: Qt.PointingHandCursor
                                                    onClicked: SettingsCtrl.removeCustomWallpaper(modelData.path)
                                                }
                                            }
                                        }

                                        Text {
                                            width: parent.width
                                            horizontalAlignment: Text.AlignHCenter
                                            text: modelData.name
                                            color: isSel ? FinnTheme.ink : FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: isSel ? Font.Medium : Font.Normal
                                            elide: Text.ElideRight
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Accessibility")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "High contrast")
                        showDivider: false
                        FinnToggle {
                            checked: FinnTheme.highContrast
                            onToggled: (v) => FinnTheme.highContrast = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "High contrast")
                            Accessible.checked: checked
                        }
                    }
                }
            }

            // ================================================================
            // 5. DISPLAY PAGE
            // ================================================================
            Column {
                id: displaysCol
                visible: win.activeNavId === "displays"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                readonly property real currentAspect: {
                    const parts = SettingsCtrl.currentResolution.split("x")
                    if (parts.length !== 2) return 1.6
                    const w = Number(parts[0])
                    const h = Number(parts[1])
                    return h > 0 && w > 0 ? w / h : 1.6
                }
                readonly property bool isAtNative: SettingsCtrl.nativeResolution.length > 0 &&
                                                   SettingsCtrl.currentResolution === SettingsCtrl.nativeResolution

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Display")
                    description: qsTranslate("FinnOS", "Resolution, scaling, and arrangement.")
                }

                // A feature card: the live monitor preview earns the larger radius.
                FinnSquircle {
                    width: parent.width
                    height: heroRow.implicitHeight + 28
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.tile
                    borderColor: FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    Row {
                        id: heroRow
                        x: 14
                        y: 14
                        width: parent.width - 28
                        spacing: 18

                        Column {
                            width: 124
                            spacing: 0
                            anchors.verticalCenter: parent.verticalCenter

                            Rectangle {
                                id: monitorBezel
                                width: 124
                                height: Math.max(58, Math.min(82, Math.round(124 / displaysCol.currentAspect)))
                                radius: FinnTheme.radiusMd
                                color: "#14161B"
                                border.color: FinnTheme.dark ? "#3A3F4A" : "#2D313B"
                                border.width: 2
                                clip: true
                                scale: SettingsCtrl.displaySwitching ? 0.94 : 1.0
                                opacity: SettingsCtrl.displaySwitching ? 0.72 : 1.0
                                Behavior on height {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 340; easing.type: Easing.OutQuint }
                                }
                                Behavior on scale {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 260; easing.type: Easing.OutQuint }
                                }
                                Behavior on opacity {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 200; easing.type: Easing.OutQuad }
                                }

                                Image {
                                    anchors.fill: parent
                                    anchors.margins: 3
                                    source: FinnTheme.wallpaperUrl
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    smooth: true
                                }
                                Rectangle {
                                    anchors.horizontalCenter: parent.horizontalCenter
                                    anchors.bottom: parent.bottom
                                    anchors.bottomMargin: 5
                                    width: Math.min(parent.width - 20, Math.round(44 * Math.min(1.5, SettingsCtrl.displayScale)))
                                    height: Math.max(4, Math.round(5 * Math.min(1.5, SettingsCtrl.displayScale)))
                                    radius: height / 2
                                    color: FinnTheme.withAlpha("#FFFFFF", 0.72)
                                    Behavior on width {
                                        enabled: !FinnTheme.reducedMotion
                                        NumberAnimation { duration: 220; easing.type: Easing.OutQuint }
                                    }
                                }
                            }
                            Rectangle {
                                anchors.horizontalCenter: parent.horizontalCenter
                                width: 24
                                height: 7
                                color: FinnTheme.dark ? "#3A3F4A" : "#B8BFC9"
                            }
                            Rectangle {
                                anchors.horizontalCenter: parent.horizontalCenter
                                width: 48
                                height: 3
                                radius: 1.5
                                color: FinnTheme.dark ? "#4A505E" : "#A2AAB6"
                            }
                        }

                        Column {
                            width: Math.max(120, parent.width - 142)
                            spacing: 6
                            anchors.verticalCenter: parent.verticalCenter

                            Row {
                                spacing: 8
                                Text {
                                    text: qsTranslate("FinnOS", "Display")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 16
                                    font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                FinnBadge {
                                    visible: displaysCol.isAtNative
                                    text: qsTranslate("FinnOS", "Native")
                                    tone: "accent"
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                text: SettingsCtrl.currentResolution.replace("x", " × ") +
                                      (SettingsCtrl.currentRefreshRate > 0
                                           ? "  ·  " + SettingsCtrl.currentRefreshRate + " Hz"
                                           : "") +
                                      "  ·  " + Math.round(SettingsCtrl.displayScale * 100) + "%"
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }

                            Text {
                                visible: SettingsCtrl.displaySwitching
                                text: qsTranslate("FinnOS", "Applying display mode...")
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Display")

                    Item {
                        width: parent.width
                        height: displayBody.implicitHeight + 28

                        Column {
                            id: displayBody
                            x: 14
                            y: 14
                            width: parent.width - 28
                            spacing: 8

                        Item {
                            width: parent.width
                            height: 22
                            Text {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Scale")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                            }
                            Text {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                text: Math.round(SettingsCtrl.displayScale * 100) + "%"
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }
                        }

                        Flow {
                            width: parent.width
                            spacing: 6
                            Repeater {
                                model: [0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0]
                                delegate: FinnButton {
                                    text: Math.round(modelData * 100) + "%"
                                    checked: Math.abs(SettingsCtrl.displayScale - modelData) < 0.01
                                    implicitHeight: 28
                                    implicitWidth: 58
                                    Accessible.role: Accessible.Button
                                    Accessible.name: qsTranslate("FinnOS", "%1 system scale").arg(text)
                                    Accessible.checked: checked
                                    onClicked: SettingsCtrl.applyDisplayScale(modelData)
                                }
                            }
                        }

                        Item {
                            width: parent.width
                            height: 16
                            Text {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "More space")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                            }
                            Text {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Larger text")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            height: 1
                            color: FinnTheme.hair
                        }

                        Text {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Resolution")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                        }

                        Text {
                            width: parent.width
                            wrapMode: Text.Wrap
                            text: SettingsCtrl.displayModesAvailable
                                ? qsTranslate("FinnOS", "Native-aspect resolutions supported by this display and GPU.")
                                : qsTranslate("FinnOS", "This graphics device reports no switchable modes.")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }

                        Flow {
                            width: parent.width
                            spacing: 6

                            Repeater {
                                model: SettingsCtrl.availableResolutions
                                delegate: FinnButton {
                                    readonly property bool isNative: modelData === SettingsCtrl.nativeResolution
                                    text: modelData.replace("x", " × ") +
                                          (isNative ? "  ·  " + qsTranslate("FinnOS", "Native") : "")
                                    checked: SettingsCtrl.currentResolution === modelData
                                    enabled: !SettingsCtrl.displaySwitching && SettingsCtrl.displayModesAvailable
                                    implicitHeight: 28
                                    Accessible.role: Accessible.Button
                                    Accessible.name: text
                                    Accessible.checked: checked
                                    onClicked: SettingsCtrl.applyResolution(modelData)
                                }
                            }
                        }

                        Rectangle {
                            visible: SettingsCtrl.availableRefreshRates.length > 0
                            width: parent.width
                            height: 1
                            color: FinnTheme.hair
                        }

                        Item {
                            width: parent.width
                            height: 48
                            visible: SettingsCtrl.availableRefreshRates.length > 0

                            Text {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Refresh rate")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                            }
                            Row {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 6
                                Repeater {
                                    model: SettingsCtrl.availableRefreshRates
                                    delegate: FinnButton {
                                        text: modelData > 0 ? modelData + " Hz" : qsTranslate("FinnOS", "Auto")
                                        checked: SettingsCtrl.currentRefreshRate === modelData
                                        enabled: !SettingsCtrl.displaySwitching && SettingsCtrl.displayModesAvailable
                                        implicitHeight: 26
                                        implicitWidth: 64
                                        Accessible.role: Accessible.Button
                                        Accessible.name: text
                                        Accessible.checked: checked
                                        onClicked: SettingsCtrl.applyRefreshRate(modelData)
                                    }
                                }
                            }
                        }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Options")

                    Item {
                        width: parent.width
                        height: 52

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: brightnessSlider.left
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: SettingsCtrl.brightnessAvailable
                                  ? qsTranslate("FinnOS", "Brightness")
                                  : qsTranslate("FinnOS", "Brightness unavailable")
                            color: SettingsCtrl.brightnessAvailable ? FinnTheme.ink : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            elide: Text.ElideRight
                        }
                        FinnSlider {
                            id: brightnessSlider
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(180, parent.width / 2)
                            height: 18
                            mode: "compact"
                            enabled: SettingsCtrl.brightnessAvailable
                            value: SettingsCtrl.brightnessAvailable ? SettingsCtrl.brightness : 0.0
                            onMoved: (v) => SettingsCtrl.setBrightnessLevel(v)
                            Accessible.name: qsTranslate("FinnOS", "Brightness")
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Screen zoom")
                        showDivider: false
                        FinnToggle {
                            checked: FinnTheme.screenZoomEnabled
                            onToggled: (v) => FinnTheme.screenZoomEnabled = v
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Screen zoom")
                            Accessible.checked: checked
                        }
                    }
                }
            }

            // ================================================================
            // 6. WI-FI PAGE
            // ================================================================
            Column {
                id: wifiCol
                visible: win.activeNavId === "wifi"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                property string pendingSsid: ""

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Wi-Fi")
                    description: qsTranslate("FinnOS", "Networks and connection.")

                    FinnButton {
                        text: qsTranslate("FinnOS", "Scan")
                        implicitHeight: 28
                        enabled: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled
                        Accessible.name: qsTranslate("FinnOS", "Scan")
                        onClicked: SettingsCtrl.scanWifi()
                    }
                }

                SettingsSection {
                    SettingsRow {
                        title: qsTranslate("FinnOS", "Wi-Fi")
                        subtitle: SettingsCtrl.wifiSsid
                        showDivider: !SettingsCtrl.wifiAvailable && SettingsCtrl.wiredConnected
                        FinnToggle {
                            enabled: SettingsCtrl.wifiAvailable && SettingsCtrl.networkManagerRunning
                            checked: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled
                            onToggled: SettingsCtrl.toggleWifi()
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Wi-Fi")
                            Accessible.checked: checked
                        }
                    }

                    SettingsRow {
                        visible: !SettingsCtrl.wifiAvailable && SettingsCtrl.wiredConnected
                        title: qsTranslate("FinnOS", "Wired connection active (%1)").arg(SettingsCtrl.wiredLabel)
                        showDivider: false

                        FinnButton {
                            text: qsTranslate("FinnOS", "Network")
                            implicitHeight: 26
                            onClicked: win.activeNavId = "network"
                        }
                    }
                }

                Text {
                    x: 4
                    width: parent.width - 4
                    visible: text.length > 0
                    text: SettingsCtrl.networkManagerRunning ? SettingsCtrl.wifiMessage
                        : qsTranslate("FinnOS", "NetworkManager is unavailable")
                    wrapMode: Text.Wrap
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Networks")
                    visible: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled
                             && (SettingsCtrl.wifiNetworks.length > 0 || wifiCol.pendingSsid.length > 0)

                    // Inline password prompt for the selected secured network.
                    Item {
                        visible: wifiCol.pendingSsid.length > 0
                        width: parent.width
                        height: 48

                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: passwordButtons.left
                            anchors.rightMargin: 8
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Password for %1").arg(wifiCol.pendingSsid)
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            elide: Text.ElideRight
                        }

                        Row {
                            id: passwordButtons
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            FinnButton {
                                text: qsTranslate("FinnOS", "Cancel")
                                implicitHeight: 26
                                onClicked: { wifiCol.pendingSsid = ""; wifiPassInput.text = "" }
                            }
                            FinnButton {
                                text: qsTranslate("FinnOS", "Connect")
                                variant: "primary"
                                implicitHeight: 26
                                onClicked: {
                                    SettingsCtrl.connectWifi(wifiCol.pendingSsid, wifiPassInput.text)
                                    wifiCol.pendingSsid = ""
                                    wifiPassInput.text = ""
                                }
                            }
                        }
                    }

                    Item {
                        visible: wifiCol.pendingSsid.length > 0
                        width: parent.width
                        height: 52

                        TextInput {
                            selectByMouse: true
                            id: wifiPassInput
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            echoMode: TextInput.Password
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            clip: true
                            onAccepted: {
                                SettingsCtrl.connectWifi(wifiCol.pendingSsid, text)
                                wifiCol.pendingSsid = ""
                                text = ""
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Enter Wi-Fi password")
                                color: FinnTheme.mute
                                font: parent.font
                                visible: parent.text.length === 0
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    Repeater {
                        model: SettingsCtrl.wifiNetworks
                        delegate: SettingsRow {
                            width: parent.width
                            title: modelData.ssid
                            subtitle: (modelData.secured ? qsTranslate("FinnOS", "Secured") : qsTranslate("FinnOS", "Open network"))
                                      + "  ·  " + modelData.strength + "%"
                            showDivider: index < SettingsCtrl.wifiNetworks.length - 1

                            FinnButton {
                                text: modelData.active ? qsTranslate("FinnOS", "Connected") : qsTranslate("FinnOS", "Connect")
                                checked: modelData.active
                                implicitHeight: 26
                                anchors.verticalCenter: parent.verticalCenter
                                onClicked: {
                                    if (modelData.active) return
                                    if (modelData.secured) {
                                        wifiCol.pendingSsid = modelData.ssid
                                        wifiPassInput.forceActiveFocus()
                                    } else {
                                        SettingsCtrl.connectWifi(modelData.ssid, "")
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 7. NETWORK PAGE
            // ================================================================
            Column {
                id: networkCol
                visible: win.activeNavId === "network"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Network")
                    description: qsTranslate("FinnOS", "Interfaces, addresses, and DNS.")

                    FinnButton {
                        text: qsTranslate("FinnOS", "Refresh")
                        implicitHeight: 28
                        Accessible.name: qsTranslate("FinnOS", "Refresh")
                        onClicked: SettingsCtrl.refreshHardware()
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Status")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Connection")
                        Text {
                            text: SettingsCtrl.wiredConnected
                                  ? qsTranslate("FinnOS", "Ethernet")
                                  : (SettingsCtrl.wifiConnected
                                     ? qsTranslate("FinnOS", "Wi-Fi")
                                     : (SettingsCtrl.ipv4Summary.length > 0 ? qsTranslate("FinnOS", "Connected") : qsTranslate("FinnOS", "Offline")))
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "IPv4 address")
                        subtitle: SettingsCtrl.wiredConnected
                                  ? SettingsCtrl.wiredLabel
                                  : (SettingsCtrl.wifiAvailable ? SettingsCtrl.wifiSsid : "")
                        showDivider: false
                        Text {
                            text: SettingsCtrl.ipv4Summary.length > 0 ? SettingsCtrl.ipv4Summary : qsTranslate("FinnOS", "Unavailable")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            width: Math.min(240, networkCol.width * 0.5)
                            horizontalAlignment: Text.AlignRight
                            elide: Text.ElideRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }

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
                            title: modelData.type + " (" + modelData.name + ")"
                            subtitle: (modelData.ipv4.length > 0 ? modelData.ipv4 : qsTranslate("FinnOS", "No IPv4"))
                                      + (modelData.mac.length > 0 ? "  ·  " + modelData.mac : "")
                            showDivider: index < SettingsCtrl.networkInterfaces.length - 1

                            FinnBadge {
                                text: modelData.connected ? qsTranslate("FinnOS", "Connected") : (modelData.up ? qsTranslate("FinnOS", "Link up") : qsTranslate("FinnOS", "Disconnected"))
                                tone: modelData.connected ? "success" : "neutral"
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Details")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "DNS servers")
                        Text {
                            text: SettingsCtrl.dnsSummary
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            width: Math.min(260, networkCol.width * 0.55)
                            horizontalAlignment: Text.AlignRight
                            elide: Text.ElideRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: "NetworkManager"
                        Text {
                            text: SettingsCtrl.nmRunning ? qsTranslate("FinnOS", "Running") : qsTranslate("FinnOS", "Not running")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Wi-Fi adapter")
                        showDivider: false
                        Text {
                            text: SettingsCtrl.wifiAvailable ? SettingsCtrl.wifiSsid : qsTranslate("FinnOS", "Not present")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }
            }

            // ================================================================
            // 8. BLUETOOTH PAGE
            // ================================================================
            Column {
                id: btCol
                visible: win.activeNavId === "bluetooth"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Bluetooth")
                    description: qsTranslate("FinnOS", "Paired and nearby devices.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Devices")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Bluetooth")
                        subtitle: SettingsCtrl.bluetoothSubtitle
                        showDivider: SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled
                        FinnToggle {
                            enabled: SettingsCtrl.bluetoothAvailable
                            checked: SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled
                            onToggled: SettingsCtrl.toggleBluetooth()
                            anchors.verticalCenter: parent.verticalCenter
                            Accessible.role: Accessible.CheckBox
                            Accessible.name: qsTranslate("FinnOS", "Bluetooth")
                            Accessible.checked: checked
                        }
                    }

                    SettingsRow {
                        visible: SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled
                                 && SettingsCtrl.bluetoothDevices.length === 0
                        title: qsTranslate("FinnOS", "No paired Bluetooth devices")
                        showDivider: false
                    }

                    Repeater {
                        model: (SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled)
                               ? SettingsCtrl.bluetoothDevices : []
                        delegate: SettingsRow {
                            width: parent.width
                            title: modelData.name.length > 0 ? modelData.name : modelData.address
                            subtitle: modelData.connected ? qsTranslate("FinnOS", "Connected") : (modelData.paired ? qsTranslate("FinnOS", "Paired") : qsTranslate("FinnOS", "Available"))
                            showDivider: index < SettingsCtrl.bluetoothDevices.length - 1

                            FinnButton {
                                text: modelData.connected ? qsTranslate("FinnOS", "Disconnect") : qsTranslate("FinnOS", "Connect")
                                implicitHeight: 26
                                anchors.verticalCenter: parent.verticalCenter
                                onClicked: SettingsCtrl.toggleBluetoothDevice(modelData.address, !modelData.connected)
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 9. USERS & ACCOUNTS PAGE (unchanged by the general settings pass)
            // ================================================================
            Column {
                id: usersCol
                visible: win.activeNavId === "users"
                width: parent.width
                spacing: 10

                property bool showAddForm: false
                property string passwdTarget: ""
                property string deleteTarget: ""
                property string newAvatarColor: "blue"

                readonly property var currentAccount: {
                    var list = SettingsCtrl.systemUsers
                    if (list && list.length > 0) {
                        for (var i = 0; i < list.length; ++i) {
                            if (list[i].isCurrent) return list[i]
                        }
                        return list[0]
                    }
                    return {
                        username: SettingsCtrl.currentUser,
                        displayName: SettingsCtrl.currentUser,
                        homeDir: "",
                        isCurrent: true,
                        isAdmin: false,
                        avatarColor: FinnTheme.avatarColor
                    }
                }

                function avatarColorFor(username) {
                    var list = SettingsCtrl.systemUsers
                    if (list) {
                        for (var i = 0; i < list.length; ++i) {
                            if (list[i].username === username) {
                                return list[i].isCurrent ? FinnTheme.avatarColor : (list[i].avatarColor || "blue")
                            }
                        }
                    }
                    return FinnTheme.avatarColor
                }

                function displayNameFor(username) {
                    var list = SettingsCtrl.systemUsers
                    if (list) {
                        for (var i = 0; i < list.length; ++i) {
                            if (list[i].username === username) return list[i].displayName
                        }
                    }
                    return username
                }

                // 1) Current User Profile Hero + Live PFP Swatch Picker
                FinnSquircle {
                    width: parent.width
                    height: profileHeroCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: profileHeroCol
                        width: parent.width
                        spacing: 0

                        // Profile header
                        Item {
                            width: parent.width
                            height: 84

                            Row {
                                anchors.left: parent.left
                                anchors.leftMargin: 14
                                anchors.right: heroPwBtn.left
                                anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 14

                                FinnAvatar {
                                    width: 56
                                    height: 56
                                    colorId: FinnTheme.avatarColor
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Column {
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 3
                                    width: Math.max(40, parent.width - 70)

                                    Row {
                                        spacing: 6
                                        width: parent.width

                                        Text {
                                            text: usersCol.currentAccount.displayName
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 16
                                            font.weight: Font.Medium
                                            elide: Text.ElideRight
                                            width: Math.min(implicitWidth, parent.width - rolePill.width - 6)
                                            anchors.verticalCenter: parent.verticalCenter
                                        }

                                        Rectangle {
                                            id: rolePill
                                            width: rolePillTxt.implicitWidth + 12
                                            height: 18
                                            radius: 9
                                            color: usersCol.currentAccount.isAdmin
                                                ? FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                                : FinnTheme.surfaceInput
                                            anchors.verticalCenter: parent.verticalCenter

                                            Text {
                                                id: rolePillTxt
                                                anchors.centerIn: parent
                                                text: usersCol.currentAccount.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard")
                                                color: usersCol.currentAccount.isAdmin ? FinnTheme.accent : FinnTheme.dim
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 10
                                                font.weight: Font.Medium
                                            }
                                        }
                                    }

                                    Text {
                                        text: "@" + usersCol.currentAccount.username +
                                              (usersCol.currentAccount.homeDir && usersCol.currentAccount.homeDir.length > 0
                                                  ? " · " + usersCol.currentAccount.homeDir
                                                  : "")
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: Font.Normal
                                        elide: Text.ElideRight
                                        width: parent.width
                                    }
                                }
                            }

                            FinnButton {
                                id: heroPwBtn
                                anchors.right: parent.right
                                anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Change password")
                                implicitHeight: 26
                                implicitWidth: 112
                                enabled: !SettingsCtrl.userActionBusy
                                onClicked: {
                                    usersCol.showAddForm = false
                                    usersCol.deleteTarget = ""
                                    var target = usersCol.currentAccount.username
                                    usersCol.passwdTarget = (usersCol.passwdTarget === target) ? "" : target
                                    pwNewInput.text = ""
                                    pwAdminInput.text = ""
                                }
                            }

                            FinnDivider {
                                anchors.bottom: parent.bottom
                                anchors.left: parent.left
                                anchors.right: parent.right
                            }
                        }

                        // Live Profile Picture color variant picker
                        Item {
                            width: parent.width
                            height: 44

                            Column {
                                anchors.left: parent.left
                                anchors.leftMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 1

                                Text {
                                    text: qsTranslate("FinnOS", "Profile picture")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                }

                                Text {
                                    text: qsTranslate("FinnOS", "Shown on lock screen, Home menu, and sidebar")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 10
                                    font.weight: Font.Normal
                                }
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                Repeater {
                                    model: FinnTheme.avatarPresets
                                    delegate: Item {
                                        width: 26
                                        height: 26
                                        readonly property bool selected: FinnTheme.avatarColor === modelData.id

                                        Rectangle {
                                            anchors.fill: parent
                                            radius: width / 2
                                            color: "transparent"
                                            border.width: parent.selected ? 1.5 : (swMa.containsMouse ? 1.0 : 0)
                                            border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                                        }

                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: parent.selected ? 18 : 20
                                            height: width
                                            radius: width / 2
                                            gradient: Gradient {
                                                GradientStop { position: 0.0; color: modelData.topColor }
                                                GradientStop { position: 1.0; color: modelData.bottomColor }
                                            }
                                        }

                                        MouseArea {
                                            id: swMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: {
                                                FinnTheme.setAvatarColor(modelData.id)
                                                SettingsCtrl.refreshUsers()
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 2) All Accounts grouped list
                FinnSquircle {
                    width: parent.width
                    height: userListCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: userListCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 36

                            Row {
                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 6

                                Text {
                                    text: qsTranslate("FinnOS", "All accounts")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Rectangle {
                                    width: Math.max(18, countTxt.implicitWidth + 10)
                                    height: 16
                                    radius: 8
                                    color: FinnTheme.surfaceInput
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: countTxt
                                        anchors.centerIn: parent
                                        text: SettingsCtrl.systemUsers.length
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Medium
                                    }
                                }
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 8
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                FinnButton {
                                    text: usersCol.showAddForm ? qsTranslate("FinnOS", "Close") : qsTranslate("FinnOS", "Add user")
                                    variant: usersCol.showAddForm ? "secondary" : "primary"
                                    implicitHeight: 22
                                    implicitWidth: 68
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: {
                                        usersCol.showAddForm = !usersCol.showAddForm
                                        usersCol.passwdTarget = ""
                                        usersCol.deleteTarget = ""
                                    }
                                }
                                FinnButton {
                                    text: qsTranslate("FinnOS", "Refresh")
                                    implicitHeight: 22
                                    implicitWidth: 60
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: SettingsCtrl.refreshUsers()
                                }
                            }

                            FinnDivider {
                                visible: SettingsCtrl.systemUsers.length > 0
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        Repeater {
                            model: SettingsCtrl.systemUsers
                            delegate: Item {
                                width: userListCol.width
                                height: 52

                                FinnSquircle {
                                    readonly property bool isLastUser: index === SettingsCtrl.systemUsers.length - 1
                                    visible: rowMa.containsMouse
                                    anchors.fill: parent
                                    anchors.leftMargin: 0.5
                                    anchors.rightMargin: 0.5
                                    anchors.bottomMargin: isLastUser ? 0.5 : 0
                                    radius: 0
                                    bottomLeftRadius: isLastUser ? 5.5 : 0
                                    bottomRightRadius: isLastUser ? 5.5 : 0
                                    borderWidth: 0
                                    specularRim: false
                                    color: FinnTheme.surfaceHover
                                }

                                MouseArea {
                                    id: rowMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    acceptedButtons: Qt.NoButton
                                }

                                Row {
                                    anchors.left: parent.left
                                    anchors.leftMargin: 12
                                    anchors.right: rowActions.left
                                    anchors.rightMargin: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 10

                                    FinnAvatar {
                                        width: 34
                                        height: 34
                                        colorId: modelData.isCurrent ? FinnTheme.avatarColor : (modelData.avatarColor || "blue")
                                        anchors.verticalCenter: parent.verticalCenter
                                    }

                                    Column {
                                        anchors.verticalCenter: parent.verticalCenter
                                        spacing: 2
                                        width: Math.max(40, parent.width - 44)

                                        Row {
                                            spacing: 5

                                            Text {
                                                text: modelData.displayName
                                                color: FinnTheme.ink
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 13
                                                font.weight: Font.Normal
                                                anchors.verticalCenter: parent.verticalCenter
                                            }

                                            Rectangle {
                                                visible: modelData.isCurrent
                                                width: youTxt.implicitWidth + 10
                                                height: 16
                                                radius: 8
                                                color: FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                                anchors.verticalCenter: parent.verticalCenter

                                                Text {
                                                    id: youTxt
                                                    anchors.centerIn: parent
                                                    text: qsTranslate("FinnOS", "You")
                                                    color: FinnTheme.accent
                                                    font.family: FinnTheme.fontFamily
                                                    font.pixelSize: 10
                                                    font.weight: Font.Medium
                                                }
                                            }

                                            Rectangle {
                                                width: acctRoleTxt.implicitWidth + 10
                                                height: 16
                                                radius: 8
                                                color: FinnTheme.surfaceInput
                                                anchors.verticalCenter: parent.verticalCenter

                                                Text {
                                                    id: acctRoleTxt
                                                    anchors.centerIn: parent
                                                    text: modelData.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard")
                                                    color: FinnTheme.dim
                                                    font.family: FinnTheme.fontFamily
                                                    font.pixelSize: 10
                                                    font.weight: Font.Normal
                                                }
                                            }
                                        }

                                        Text {
                                            text: "@" + modelData.username +
                                                  (modelData.homeDir && modelData.homeDir.length > 0 ? " · " + modelData.homeDir : "")
                                            color: FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: Font.Normal
                                            elide: Text.ElideRight
                                            width: parent.width
                                        }
                                    }
                                }

                                Row {
                                    id: rowActions
                                    anchors.right: parent.right
                                    anchors.rightMargin: 8
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 4

                                    FinnButton {
                                        text: qsTranslate("FinnOS", "Password")
                                        implicitHeight: 22
                                        implicitWidth: 66
                                        enabled: !SettingsCtrl.userActionBusy
                                        onClicked: {
                                            usersCol.showAddForm = false
                                            usersCol.deleteTarget = ""
                                            usersCol.passwdTarget = (usersCol.passwdTarget === modelData.username) ? "" : modelData.username
                                            pwNewInput.text = ""
                                            pwAdminInput.text = ""
                                        }
                                    }

                                    FinnButton {
                                        visible: !modelData.isCurrent
                                        text: qsTranslate("FinnOS", "Remove")
                                        variant: "danger"
                                        implicitHeight: 22
                                        implicitWidth: 60
                                        enabled: !SettingsCtrl.userActionBusy
                                        onClicked: {
                                            usersCol.showAddForm = false
                                            usersCol.passwdTarget = ""
                                            usersCol.deleteTarget = (usersCol.deleteTarget === modelData.username) ? "" : modelData.username
                                            delAdminInput.text = ""
                                        }
                                    }
                                }

                                FinnDivider {
                                    visible: index < SettingsCtrl.systemUsers.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }

                // 3) Inline Add User grouped form (with live PFP preview + color picker)
                FinnSquircle {
                    visible: usersCol.showAddForm
                    width: parent.width
                    height: addFormCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: addFormCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "New user"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Medium }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Avatar preview + color picker for new user
                        Item {
                            width: parent.width
                            height: 54

                            Row {
                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                FinnAvatar {
                                    width: 36
                                    height: 36
                                    colorId: usersCol.newAvatarColor
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: qsTranslate("FinnOS", "Profile picture")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                Repeater {
                                    model: FinnTheme.avatarPresets
                                    delegate: Item {
                                        width: 22
                                        height: 22
                                        readonly property bool selected: usersCol.newAvatarColor === modelData.id

                                        Rectangle {
                                            anchors.fill: parent
                                            radius: width / 2
                                            color: "transparent"
                                            border.width: parent.selected ? 1.5 : (newSwMa.containsMouse ? 1.0 : 0)
                                            border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                                        }

                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: parent.selected ? 14 : 16
                                            height: width
                                            radius: width / 2
                                            gradient: Gradient {
                                                GradientStop { position: 0.0; color: modelData.topColor }
                                                GradientStop { position: 1.0; color: modelData.bottomColor }
                                            }
                                        }

                                        MouseArea {
                                            id: newSwMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: usersCol.newAvatarColor = modelData.id
                                        }
                                    }
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Full name"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: addFullName
                                anchors.right: parent.right; anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "e.g. Alex Rivera"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Username"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: addUsername
                                anchors.right: parent.right; anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "lowercase, no spaces"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: addPassword
                                anchors.right: parent.right; anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: addIsAdmin.checked ? qsTranslate("FinnOS", "Required for administrator") : qsTranslate("FinnOS", "Optional (no password)"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Administrator"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnToggle {
                                id: addIsAdmin
                                anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                                checked: false
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width
                            height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: addAdminPw
                                anchors.right: parent.right; anchors.rightMargin: 12
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 36
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton {
                                    text: qsTranslate("FinnOS", "Cancel")
                                    implicitHeight: 22; implicitWidth: 56
                                    onClicked: usersCol.showAddForm = false
                                }
                                FinnButton {
                                    text: SettingsCtrl.userActionBusy ? qsTranslate("FinnOS", "Creating...") : qsTranslate("FinnOS", "Create")
                                    variant: "primary"
                                    implicitHeight: 22; implicitWidth: 68
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: {
                                        if (addIsAdmin.checked && addPassword.text.length === 0) {
                                            SettingsCtrl.createUser(addFullName.text, addUsername.text, addPassword.text, addIsAdmin.checked, addAdminPw.text, usersCol.newAvatarColor)
                                            return
                                        }
                                        SettingsCtrl.createUser(addFullName.text, addUsername.text, addPassword.text, addIsAdmin.checked, addAdminPw.text, usersCol.newAvatarColor)
                                        addFullName.text = ""; addUsername.text = ""; addPassword.text = ""; addAdminPw.text = ""
                                        usersCol.newAvatarColor = "blue"
                                        usersCol.showAddForm = false
                                    }
                                }
                            }
                        }
                    }
                }

                // 4) Inline Change Password grouped form
                FinnSquircle {
                    visible: usersCol.passwdTarget.length > 0
                    width: parent.width
                    height: pwFormCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: pwFormCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width; height: 38
                            Row {
                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8
                                FinnAvatar {
                                    width: 22
                                    height: 22
                                    colorId: usersCol.avatarColorFor(usersCol.passwdTarget)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                Text {
                                    text: qsTranslate("FinnOS", "Change password for ") + usersCol.displayNameFor(usersCol.passwdTarget) + " (@" + usersCol.passwdTarget + ")"
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "New password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: pwNewInput
                                anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Enter new password"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width; height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: pwAdminInput
                                anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 36
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton { text: qsTranslate("FinnOS", "Cancel"); implicitHeight: 22; implicitWidth: 56; onClicked: usersCol.passwdTarget = "" }
                                FinnButton {
                                    text: qsTranslate("FinnOS", "Save"); variant: "primary"; implicitHeight: 22; implicitWidth: 56
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: {
                                        SettingsCtrl.changeUserPassword(usersCol.passwdTarget, pwNewInput.text, pwAdminInput.text)
                                        usersCol.passwdTarget = ""
                                    }
                                }
                            }
                        }
                    }
                }

                // 5) Inline Remove User confirmation
                FinnSquircle {
                    visible: usersCol.deleteTarget.length > 0
                    width: parent.width
                    height: delFormCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: FinnTheme.danger
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: delFormCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width; height: 38
                            Row {
                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8
                                FinnAvatar {
                                    width: 22
                                    height: 22
                                    colorId: usersCol.avatarColorFor(usersCol.deleteTarget)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                Text {
                                    text: qsTranslate("FinnOS", "Remove ") + usersCol.displayNameFor(usersCol.deleteTarget) + " (@" + usersCol.deleteTarget + ") and home directory?"
                                    color: FinnTheme.danger
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width; height: 32
                            Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                selectByMouse: true
                                id: delAdminInput
                                anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 36
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton { text: qsTranslate("FinnOS", "Cancel"); implicitHeight: 22; implicitWidth: 56; onClicked: usersCol.deleteTarget = "" }
                                FinnButton {
                                    text: qsTranslate("FinnOS", "Remove"); variant: "danger"; implicitHeight: 22; implicitWidth: 64
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: {
                                        SettingsCtrl.deleteUser(usersCol.deleteTarget, delAdminInput.text)
                                        usersCol.deleteTarget = ""
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 10. GENERAL PAGE
            // ================================================================
            Column {
                id: generalCol
                visible: win.activeNavId === "privacy" || win.activeNavId === "general"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "General")
                    description: qsTranslate("FinnOS", "Device, updates, and security.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Device")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Device name")
                        Text {
                            text: SettingsCtrl.deviceName
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideRight
                            width: Math.min(220, generalCol.width * 0.5)
                            horizontalAlignment: Text.AlignRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Hostname")
                        Text {
                            text: SettingsCtrl.hostname
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideRight
                            width: Math.min(220, generalCol.width * 0.5)
                            horizontalAlignment: Text.AlignRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Software Update")

                        Row {
                            spacing: 8
                            anchors.verticalCenter: parent.verticalCenter
                            Text {
                                text: SettingsCtrl.updateStatus
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                elide: Text.ElideRight
                                width: Math.min(200, generalCol.width * 0.42)
                                anchors.verticalCenter: parent.verticalCenter
                            }
                            FinnButton {
                                text: qsTranslate("FinnOS", "Open")
                                implicitHeight: 26
                                onClicked: win.openEmbeddedUpdates()
                            }
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Language & Keyboard")

                        Row {
                            spacing: 8
                            anchors.verticalCenter: parent.verticalCenter
                            Text {
                                text: SettingsCtrl.keyboardLayoutLabel
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                elide: Text.ElideRight
                                width: Math.min(190, generalCol.width * 0.4)
                                anchors.verticalCenter: parent.verticalCenter
                            }
                            FinnButton {
                                text: qsTranslate("FinnOS", "Open")
                                implicitHeight: 26
                                onClicked: win.activeNavId = "language"
                            }
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Compatibility runtimes")
                        showDivider: false
                        FinnButton {
                            text: qsTranslate("FinnOS", "Open")
                            implicitHeight: 26
                            anchors.verticalCenter: parent.verticalCenter
                            onClicked: win.activeNavId = "compat"
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Security")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Auto-lock after inactivity")

                        Row {
                            spacing: 4
                            anchors.verticalCenter: parent.verticalCenter
                            Repeater {
                                model: [
                                    { m: 0, l: qsTranslate("FinnOS", "Never") },
                                    { m: 2, l: "2m" },
                                    { m: 5, l: "5m" },
                                    { m: 15, l: "15m" }
                                ]
                                delegate: FinnButton {
                                    text: modelData.l
                                    checked: SettingsCtrl.autoLockMinutes === modelData.m
                                    implicitHeight: 24
                                    implicitWidth: 44
                                    onClicked: SettingsCtrl.autoLockMinutes = modelData.m
                                }
                            }
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Lock screen wallpaper")
                        showDivider: false

                        Row {
                            spacing: 8
                            anchors.verticalCenter: parent.verticalCenter
                            Text {
                                text: SettingsCtrl.lockWallpaperPath.length > 0 ? SettingsCtrl.lockWallpaperPath.split("/").pop() : qsTranslate("FinnOS", "Default")
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                elide: Text.ElideRight
                                width: Math.min(170, generalCol.width * 0.36)
                                anchors.verticalCenter: parent.verticalCenter
                            }
                            FinnButton {
                                text: qsTranslate("FinnOS", "Change")
                                implicitHeight: 26
                                onClicked: win.activeNavId = "appearance"
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 11. LANGUAGE & KEYBOARD PAGE
            // ================================================================
            Column {
                id: languageCol
                visible: win.activeNavId === "language" || win.activeNavId === "keyboard"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                property string langFilter: ""
                property string kbFilter: ""
                readonly property var filteredLanguages: {
                    var src = SettingsCtrl.availableLanguages || []
                    var q = langFilter
                    if (q.length === 0) return src
                    var out = []
                    for (var i = 0; i < src.length; ++i) {
                        var it = src[i]
                        if (it.name.toLowerCase().indexOf(q) >= 0 ||
                            it.nativeName.toLowerCase().indexOf(q) >= 0 ||
                            it.code.toLowerCase().indexOf(q) >= 0) {
                            out.push(it)
                        }
                    }
                    return out
                }
                readonly property var filteredKeyboardLayouts: {
                    var src = SettingsCtrl.availableKeyboardLayouts || []
                    var q = kbFilter
                    if (q.length === 0) return src
                    var out = []
                    for (var i = 0; i < src.length; ++i) {
                        var it = src[i]
                        if (it.name.toLowerCase().indexOf(q) >= 0 ||
                            it.sample.toLowerCase().indexOf(q) >= 0 ||
                            it.code.toLowerCase().indexOf(q) >= 0) {
                            out.push(it)
                        }
                    }
                    return out
                }

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Language & Keyboard")
                    description: qsTranslate("FinnOS", "System language and input.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Current")

                    SettingsRow {
                        title: qsTranslate("FinnOS", "System language")
                        Text {
                            text: SettingsCtrl.systemLanguageLabel + " (" + SettingsCtrl.systemLocale + ")"
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideRight
                            width: Math.min(230, languageCol.width * 0.5)
                            horizontalAlignment: Text.AlignRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }

                    SettingsRow {
                        title: qsTranslate("FinnOS", "Keyboard layout")
                        showDivider: false
                        Text {
                            text: SettingsCtrl.keyboardLayoutLabel + " (" + SettingsCtrl.keyboardLayout + ")"
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideRight
                            width: Math.min(230, languageCol.width * 0.5)
                            horizontalAlignment: Text.AlignRight
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Language")

                    Item {
                        width: parent.width
                        height: 44

                        FinnSearchField {
                            id: langSearchField
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            height: 28
                            fontSize: 11
                            glassStyle: false
                            placeholderText: qsTranslate("FinnOS", "Filter languages")
                            onTextEdited: (t) => languageCol.langFilter = t.trim().toLowerCase()
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    Item {
                        width: parent.width
                        height: Math.min(200, Math.max(48, langListCol.implicitHeight))

                        Text {
                            visible: languageCol.filteredLanguages.length === 0
                            anchors.centerIn: parent
                            text: qsTranslate("FinnOS", "No matching languages")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        Flickable {
                            anchors.fill: parent
                            visible: languageCol.filteredLanguages.length > 0
                            contentHeight: langListCol.implicitHeight
                            clip: true
                            boundsBehavior: Flickable.DragOverBounds

                            Column {
                                id: langListCol
                                width: parent.width
                                spacing: 0

                                Repeater {
                                    model: languageCol.filteredLanguages
                                    delegate: Item {
                                        readonly property bool isCurrent: SettingsCtrl.systemLocale.toLowerCase() === modelData.code.toLowerCase()
                                        readonly property bool isFirst: index === 0
                                        readonly property bool isLast: index === languageCol.filteredLanguages.length - 1
                                        width: langListCol.width
                                        height: 40

                                        FinnSquircle {
                                            visible: isCurrent || langRowMa.containsMouse
                                            anchors.fill: parent
                                            radius: 0
                                            topLeftRadius: isFirst ? FinnTheme.radiusMd : 0
                                            topRightRadius: isFirst ? FinnTheme.radiusMd : 0
                                            bottomLeftRadius: isLast ? FinnTheme.radiusMd : 0
                                            bottomRightRadius: isLast ? FinnTheme.radiusMd : 0
                                            borderWidth: 0
                                            specularRim: false
                                            color: isCurrent ? FinnTheme.tileOn : FinnTheme.surfaceHover
                                        }

                                        Row {
                                            anchors.left: parent.left
                                            anchors.leftMargin: 14
                                            anchors.right: langCode.left
                                            anchors.rightMargin: 8
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 8

                                            Text {
                                                text: modelData.name
                                                color: isCurrent ? FinnTheme.on : FinnTheme.ink
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 14
                                                font.weight: isCurrent ? Font.Medium : Font.Normal
                                                anchors.verticalCenter: parent.verticalCenter
                                            }

                                            Text {
                                                text: modelData.nativeName
                                                color: FinnTheme.mute
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 12
                                                anchors.verticalCenter: parent.verticalCenter
                                            }
                                        }

                                        Row {
                                            id: langCode
                                            anchors.right: parent.right
                                            anchors.rightMargin: 14
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 8

                                            Text {
                                                text: modelData.code
                                                color: FinnTheme.mute
                                                font.family: FinnTheme.fontMono
                                                font.pixelSize: 10
                                                anchors.verticalCenter: parent.verticalCenter
                                            }

                                            Rectangle {
                                                visible: isCurrent
                                                width: 8
                                                height: 8
                                                radius: 4
                                                color: FinnTheme.accent
                                                anchors.verticalCenter: parent.verticalCenter
                                            }
                                        }

                                        MouseArea {
                                            id: langRowMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: SettingsCtrl.setSystemLanguage(modelData.code)
                                        }

                                        Rectangle {
                                            visible: !isLast
                                            anchors.left: parent.left
                                            anchors.right: parent.right
                                            anchors.bottom: parent.bottom
                                            height: 1
                                            color: FinnTheme.hair
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Keyboard")

                    Item {
                        width: parent.width
                        height: 44

                        FinnSearchField {
                            id: kbSearchField
                            anchors.left: parent.left
                            anchors.leftMargin: 14
                            anchors.right: parent.right
                            anchors.rightMargin: 14
                            anchors.verticalCenter: parent.verticalCenter
                            height: 28
                            fontSize: 11
                            glassStyle: false
                            placeholderText: qsTranslate("FinnOS", "Filter layouts")
                            onTextEdited: (t) => languageCol.kbFilter = t.trim().toLowerCase()
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: 1
                            color: FinnTheme.hair
                        }
                    }

                    Item {
                        width: parent.width
                        height: Math.min(200, Math.max(48, kbListCol.implicitHeight))

                        Text {
                            visible: languageCol.filteredKeyboardLayouts.length === 0
                            anchors.centerIn: parent
                            text: qsTranslate("FinnOS", "No matching layouts")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        Flickable {
                            anchors.fill: parent
                            visible: languageCol.filteredKeyboardLayouts.length > 0
                            contentHeight: kbListCol.implicitHeight
                            clip: true
                            boundsBehavior: Flickable.DragOverBounds

                            Column {
                                id: kbListCol
                                width: parent.width
                                spacing: 0

                                Repeater {
                                    model: languageCol.filteredKeyboardLayouts
                                    delegate: Item {
                                        readonly property bool isCurrent: SettingsCtrl.keyboardLayout === modelData.code
                                        readonly property bool isFirst: index === 0
                                        readonly property bool isLast: index === languageCol.filteredKeyboardLayouts.length - 1
                                        width: kbListCol.width
                                        height: 40

                                        FinnSquircle {
                                            visible: isCurrent || kbRowMa.containsMouse
                                            anchors.fill: parent
                                            radius: 0
                                            topLeftRadius: isFirst ? FinnTheme.radiusMd : 0
                                            topRightRadius: isFirst ? FinnTheme.radiusMd : 0
                                            bottomLeftRadius: isLast ? FinnTheme.radiusMd : 0
                                            bottomRightRadius: isLast ? FinnTheme.radiusMd : 0
                                            borderWidth: 0
                                            specularRim: false
                                            color: isCurrent ? FinnTheme.tileOn : FinnTheme.surfaceHover
                                        }

                                        Row {
                                            anchors.left: parent.left
                                            anchors.leftMargin: 14
                                            anchors.right: kbCode.left
                                            anchors.rightMargin: 8
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 8

                                            Text {
                                                text: modelData.name
                                                color: isCurrent ? FinnTheme.on : FinnTheme.ink
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 14
                                                font.weight: isCurrent ? Font.Medium : Font.Normal
                                                anchors.verticalCenter: parent.verticalCenter
                                            }

                                            Text {
                                                text: modelData.sample
                                                color: FinnTheme.mute
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 12
                                                anchors.verticalCenter: parent.verticalCenter
                                            }
                                        }

                                        Row {
                                            id: kbCode
                                            anchors.right: parent.right
                                            anchors.rightMargin: 14
                                            anchors.verticalCenter: parent.verticalCenter
                                            spacing: 8

                                            Text {
                                                text: modelData.code.toUpperCase()
                                                color: FinnTheme.mute
                                                font.family: FinnTheme.fontMono
                                                font.pixelSize: 10
                                                anchors.verticalCenter: parent.verticalCenter
                                            }

                                            Rectangle {
                                                visible: isCurrent
                                                width: 8
                                                height: 8
                                                radius: 4
                                                color: FinnTheme.accent
                                                anchors.verticalCenter: parent.verticalCenter
                                            }
                                        }

                                        MouseArea {
                                            id: kbRowMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: SettingsCtrl.setKeyboardLayout(modelData.code, SettingsCtrl.keyboardVariant)
                                        }

                                        Rectangle {
                                            visible: !isLast
                                            anchors.left: parent.left
                                            anchors.right: parent.right
                                            anchors.bottom: parent.bottom
                                            height: 1
                                            color: FinnTheme.hair
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Layout test")

                    Item {
                        width: parent.width
                        height: layoutTestBody.implicitHeight + 28

                        Column {
                            id: layoutTestBody
                            x: 14
                            y: 14
                            width: parent.width - 28
                            spacing: 8

                        Text {
                            text: qsTranslate("FinnOS", "Variant")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                        }

                        Flow {
                            width: parent.width
                            spacing: 6

                            Repeater {
                                model: SettingsCtrl.availableKeyboardVariants
                                delegate: FinnButton {
                                    text: modelData.name
                                    checked: SettingsCtrl.keyboardVariant === modelData.code
                                    implicitHeight: 26
                                    onClicked: SettingsCtrl.setKeyboardLayout(SettingsCtrl.keyboardLayout, modelData.code)
                                }
                            }
                        }

                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            height: 1
                            color: FinnTheme.hair
                        }

                        Item {
                            width: parent.width
                            height: 40

                            Text {
                                id: kbTestLabel
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Type to test")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                            }

                            FinnSquircle {
                                anchors.left: kbTestLabel.right
                                anchors.leftMargin: 12
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                height: 28
                                radius: FinnTheme.radiusSm
                                color: FinnTheme.surfaceInput
                                borderColor: kbTestInput.activeFocus ? FinnTheme.accent : FinnTheme.hair
                                borderWidth: kbTestInput.activeFocus ? 1.5 : 1
                                specularRim: false

                                Text {
                                    visible: kbTestInput.text.length === 0
                                    anchors.left: parent.left
                                    anchors.leftMargin: 8
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "Test keyboard layout")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                }

                                TextInput {
                                    selectByMouse: true
                                    id: kbTestInput
                                    anchors.fill: parent
                                    anchors.leftMargin: 8
                                    anchors.rightMargin: 8
                                    verticalAlignment: TextInput.AlignVCenter
                                    color: FinnTheme.ink
                                    selectionColor: FinnTheme.accent
                                    selectedTextColor: FinnTheme.fill
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    clip: true
                                }
                            }
                        }
                        }
                    }
                }
            }

            // ================================================================
            // 12. COMPATIBILITY RUNTIMES PAGE
            // ================================================================
            Column {
                id: compatCol
                visible: win.activeNavId === "compat"
                x: win.pageInset
                width: parent.width - 2 * win.pageInset
                spacing: 12

                SettingsPageHeader {
                    title: qsTranslate("FinnOS", "Compatibility")
                    description: qsTranslate("FinnOS", "Runtimes for apps from other platforms.")
                }

                SettingsSection {
                    title: qsTranslate("FinnOS", "Runtimes")

                    Repeater {
                        model: SettingsCtrl.compatRuntimes
                        delegate: SettingsRow {
                            width: parent.width
                            implicitHeight: 56
                            title: modelData.name
                            subtitle: modelData.description
                            showDivider: index < SettingsCtrl.compatRuntimes.length - 1

                            FinnBadge {
                                text: modelData.status
                                tone: modelData.available ? "success" : "neutral"
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }
            }
        }
    }

    // ========================================================================
    // NATIVE QML PHOTO PICKER SHEET (Wayland-safe, zero QWidget dependency)
    // ========================================================================
    Rectangle {
        id: photoPickerBackdrop
        visible: opacity > 0.01
        opacity: appearanceCol.photoPickerOpen ? 1.0 : 0.0
        Behavior on opacity {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: appearanceCol.photoPickerOpen ? FinnTheme.motionScrimIn : FinnTheme.motionScrimOut
                easing.type: appearanceCol.photoPickerOpen ? Easing.OutCubic : Easing.InCubic
            }
        }
        anchors.fill: parent
        z: 500
        color: FinnTheme.withAlpha("#000000", 0.45)

        MouseArea {
            anchors.fill: parent
            onClicked: appearanceCol.photoPickerOpen = false
        }

        FinnSquircle {
            anchors.centerIn: parent
            width: Math.min(parent.width - 40, 560)
            height: Math.min(parent.height - 40, 410)
            radius: FinnTheme.radiusMd
            color: FinnTheme.tile
            borderColor: FinnTheme.hair
            borderWidth: 1
            specularRim: false
            scale: appearanceCol.photoPickerOpen ? 1.0 : 0.97
            Behavior on scale {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation {
                    duration: appearanceCol.photoPickerOpen ? FinnTheme.motionSurfaceOpen : FinnTheme.motionSurfaceClose
                    easing.type: appearanceCol.photoPickerOpen ? Easing.OutCubic : Easing.InCubic
                }
            }

            MouseArea { anchors.fill: parent } // absorb clicks inside modal

            Column {
                anchors.fill: parent
                spacing: 0

                Item {
                    width: parent.width
                    height: 48

                    Row {
                        x: 14
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8

                        FinnIconButton {
                            iconName: "arrow-up"
                            buttonSize: 28
                            iconSize: 14
                            radius: FinnTheme.radiusSm
                            Accessible.name: qsTranslate("FinnOS", "Up")
                            onClicked: appearanceCol.navigatePhotoPicker(SettingsCtrl.parentDirOf(appearanceCol.photoPickerDir))
                        }

                        Column {
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 1
                            Text {
                                text: qsTranslate("FinnOS", "Choose Wallpaper Photo")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.Medium
                            }
                            Text {
                                text: appearanceCol.photoPickerDir
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 10
                                elide: Text.ElideMiddle
                                width: 320
                            }
                        }
                    }

                    FinnButton {
                        anchors.right: parent.right
                        anchors.rightMargin: 12
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitWidth: 62
                        implicitHeight: 26
                        onClicked: appearanceCol.photoPickerOpen = false
                    }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        height: 1
                        color: FinnTheme.hair
                    }
                }

                Row {
                    width: parent.width
                    height: parent.height - 48

                    Rectangle {
                        width: 136
                        height: parent.height
                        color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.03) : FinnTheme.withAlpha("#000000", 0.025)

                        Column {
                            anchors.fill: parent
                            anchors.margins: 8
                            spacing: 4

                            Repeater {
                                model: appearanceCol.photoPickerOpen ? SettingsCtrl.photoPickerPlaces() : []
                                delegate: Rectangle {
                                    width: parent.width
                                    height: 32
                                    radius: FinnTheme.radiusSm
                                    readonly property bool isHere: appearanceCol.photoPickerDir === modelData.path
                                    color: isHere
                                        ? FinnTheme.accent
                                        : (placeMa.containsMouse ? FinnTheme.surfaceHover : "transparent")

                                    Row {
                                        x: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        spacing: 7

                                        FinnIcon {
                                            name: modelData.icon
                                            size: 14
                                            tint: isHere ? "#FFFFFF" : FinnTheme.dim
                                            anchors.verticalCenter: parent.verticalCenter
                                        }

                                        Text {
                                            text: modelData.label
                                            color: isHere ? "#FFFFFF" : FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: isHere ? Font.Medium : Font.Normal
                                            anchors.verticalCenter: parent.verticalCenter
                                        }
                                    }

                                    MouseArea {
                                        id: placeMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: appearanceCol.navigatePhotoPicker(modelData.path)
                                    }
                                }
                            }
                        }

                        Rectangle {
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.bottom: parent.bottom
                            width: 1
                            color: FinnTheme.hair
                        }
                    }

                    Flickable {
                        width: parent.width - 136
                        height: parent.height
                        contentWidth: width
                        contentHeight: pickerGrid.implicitHeight + 24
                        clip: true

                        Text {
                            visible: appearanceCol.photoPickerEntries.length === 0
                            anchors.centerIn: parent
                            text: qsTranslate("FinnOS", "No photos or folders here")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        Grid {
                            id: pickerGrid
                            x: 12
                            y: 12
                            width: parent.width - 24
                            columns: 3
                            columnSpacing: 10
                            rowSpacing: 10
                            readonly property real cellW: (width - 20) / 3

                            Repeater {
                                model: appearanceCol.photoPickerEntries
                                delegate: Column {
                                    width: pickerGrid.cellW
                                    spacing: 4

                                    Rectangle {
                                        width: parent.width
                                        height: Math.round(parent.width * 0.68)
                                        radius: FinnTheme.radiusMd
                                        clip: true
                                        color: cellMa.containsMouse
                                            ? FinnTheme.surfaceHover
                                            : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.06) : FinnTheme.withAlpha("#000000", 0.04))
                                        border.color: cellMa.containsMouse ? FinnTheme.accent : FinnTheme.hair
                                        border.width: cellMa.containsMouse ? 2 : 1

                                        FinnIcon {
                                            visible: modelData.isDir
                                            anchors.centerIn: parent
                                            name: "folder"
                                            size: 28
                                            tint: FinnTheme.accent
                                        }

                                        Image {
                                            visible: !modelData.isDir
                                            anchors.fill: parent
                                            anchors.margins: 1
                                            source: modelData.url
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: false
                                        }

                                        MouseArea {
                                            id: cellMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: {
                                                if (modelData.isDir) {
                                                    appearanceCol.navigatePhotoPicker(modelData.path)
                                                } else {
                                                    var tgt = (appearanceCol.previewTarget === "lock" && !SettingsCtrl.lockMatchesDesktop)
                                                        ? "lock" : "both"
                                                    if (SettingsCtrl.importWallpaperFile(modelData.path, tgt)) {
                                                        appearanceCol.photoPickerOpen = false
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    Text {
                                        width: parent.width
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.name
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        elide: Text.ElideMiddle
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
