import QtQuick
import FinnUI 1.0

// FinnOS System Settings (adaptive Desktop / Tablet / Mobile / TV).
// Unified on the Sound (71:54) & About (20:98) FinnUI design language:
// single-weight Fixel Display Regular, r=6 whisper-thin 0.5px hairSoft surfaces,
// 10px bento grids, and flush 32px grouped rows with 0.5px full-bleed dividers.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 800
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: "Settings"
    pageTitle: activeNavId === "about" ? "About this device" : titleForPage(activeNavId)
    activeNavId: InitialPage && InitialPage.length > 0 ? InitialPage : "about"
    mobileDetailOpen: InitialPage && InitialPage.length > 0 && InitialPage !== "about"

    readonly property color groupBg: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
    readonly property color groupBorder: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"

    navItems: {
        var items = []
        if (SettingsCtrl.wifiAvailable) {
            items.push({ id: "wifi", label: "Wi-Fi", icon: "wifi", badgeColor: "#007BFF", section: "network" })
        }
        if (SettingsCtrl.bluetoothAvailable) {
            items.push({ id: "bluetooth", label: "Bluetooth", icon: "bluetooth", badgeColor: "#007BFF", section: "network" })
        }
        items.push({
            id: "network",
            label: (SettingsCtrl.wiredConnected && !SettingsCtrl.wifiAvailable) ? "Ethernet" : "Network",
            icon: (SettingsCtrl.wiredConnected && !SettingsCtrl.wifiAvailable) ? "ethernet" : "globe",
            badgeColor: "#007BFF",
            section: "network"
        })
        items.push({ id: "general", label: "General", icon: "cog", badgeColor: "#AEAEAE", section: "system" })
        items.push({ id: "users", label: "Users", icon: "user", badgeColor: "#007BFF", section: "system" })
        items.push({ id: "appearance", label: "Appearance", icon: "swatch-book", badgeColor: "#000000", section: "system" })
        items.push({ id: "displays", label: "Display", icon: "sun-dim", badgeColor: "#007BFF", section: "system" })
        items.push({ id: "sound", label: "Sound", icon: SettingsCtrl.volumeIcon, badgeColor: "#FF0000", section: "system" })
        items.push({
            id: "power",
            label: SettingsCtrl.batteryAvailable ? "Battery" : "Power",
            icon: SettingsCtrl.batteryIcon,
            badgeColor: "#22C55E",
            section: "system"
        })
        items.push({ id: "about", label: "About", icon: "info", badgeColor: "#007BFF", section: "info" })
        return items
    }

    function titleForPage(id) {
        if (id === "privacy") return "General"
        if (id === "updates") return "Software Update"
        if (id === "compat") return "Compatibility"
        if (id === "power") return SettingsCtrl.batteryAvailable ? "Battery" : "Power"
        for (var i = 0; i < navItems.length; ++i) {
            if (navItems[i].id === id) return navItems[i].label
        }
        return "Settings"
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
        anchors.fill: parent
        contentWidth: width
        contentHeight: pageStack.implicitHeight + 24
        clip: true
        boundsBehavior: Flickable.DragOverBounds

        Item {
            id: pageStack
            width: parent.width
            implicitHeight: {
                if (win.activeNavId === "about") return aboutCol.implicitHeight
                if (win.activeNavId === "sound") return soundCol.implicitHeight
                if (win.activeNavId === "power") return powerCol.implicitHeight
                if (win.activeNavId === "appearance") return appearanceCol.implicitHeight
                if (win.activeNavId === "displays") return displaysCol.implicitHeight
                if (win.activeNavId === "wifi") return wifiCol.implicitHeight
                if (win.activeNavId === "network") return networkCol.implicitHeight
                if (win.activeNavId === "bluetooth") return btCol.implicitHeight
                if (win.activeNavId === "users") return usersCol.implicitHeight
                if (win.activeNavId === "privacy" || win.activeNavId === "general") return generalCol.implicitHeight
                if (win.activeNavId === "updates") return updatesCol.implicitHeight
                return compatCol.implicitHeight
            }

            // ================================================================
            // 1. ABOUT PAGE (Exact Figma Settings - About 20:98 Bento Layout)
            // ================================================================
            Column {
                id: aboutCol
                visible: win.activeNavId === "about"
                width: parent.width
                spacing: 10

                Grid {
                    width: parent.width
                    columns: win.isMobile ? 1 : 2
                    columnSpacing: 10
                    rowSpacing: 10
                    readonly property real colW: columns === 1 ? width : (width - 10) / 2

                    FinnHeroCard {
                        width: parent.colW
                        height: win.isTv ? 186 : 150
                        productName: SettingsCtrl.osName
                        editionName: SettingsCtrl.osVersion
                    }

                    Column {
                        width: parent.colW
                        spacing: 10

                        FinnStatCard {
                            width: parent.width
                            height: win.isTv ? 88 : 70
                            label: "RAM"
                            primaryValue: SettingsCtrl.memoryPrimary
                            mutedSuffix: SettingsCtrl.memorySuffix
                            tvMode: win.isTv
                        }

                        FinnStatCard {
                            width: parent.width
                            height: win.isTv ? 88 : 70
                            label: "Storage"
                            primaryValue: SettingsCtrl.storagePrimary
                            mutedSuffix: SettingsCtrl.storageSuffix
                            tvMode: win.isTv
                        }
                    }
                }

                Grid {
                    width: parent.width
                    columns: win.isMobile ? 1 : 2
                    columnSpacing: 10
                    rowSpacing: 10
                    readonly property real cardW: columns === 1 ? width : (width - 10) / 2

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "CPU"
                        primaryValue: SettingsCtrl.processorPrimary
                        mutedSuffix: SettingsCtrl.processorSuffix
                        tvMode: win.isTv
                    }

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "GPU"
                        primaryValue: SettingsCtrl.graphicsPrimary
                        mutedSuffix: SettingsCtrl.graphicsSuffix
                        tvMode: win.isTv
                    }
                }
            }

            // ================================================================
            // 2. SOUND PAGE (PipeWire Output + Exact Figma Sound 71:54 Alerts)
            // ================================================================
            Column {
                id: soundCol
                visible: win.activeNavId === "sound"
                width: parent.width
                spacing: 10

                // Live PipeWire Output Volume, Mute & Sink Selector
                FinnSquircle {
                    width: parent.width
                    height: outputSoundCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: outputSoundCol
                        width: parent.width
                        spacing: 0

                        // Row 1: Output volume + mute toggle
                        Item {
                            width: parent.width
                            height: 36

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.audioAvailable ? "Output volume" : "Output volume (PipeWire unavailable)"
                                color: SettingsCtrl.audioAvailable ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                FinnIconButton {
                                    iconName: SettingsCtrl.volumeIcon
                                    buttonSize: 22
                                    iconSize: 16
                                    radius: 5
                                    enabled: SettingsCtrl.audioAvailable
                                    iconColor: SettingsCtrl.audioMuted ? FinnTheme.danger : FinnTheme.ink
                                    anchors.verticalCenter: parent.verticalCenter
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
                                }

                                Text {
                                    width: 38
                                    horizontalAlignment: Text.AlignRight
                                    text: !SettingsCtrl.audioAvailable
                                        ? "—"
                                        : (SettingsCtrl.audioMuted ? "Muted" : Math.round(SettingsCtrl.outputVolume * 100) + "%")
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Row 2: Active PipeWire Output Device
                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Output device"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: Text.AlignRight
                                elide: Text.ElideRight
                                text: SettingsCtrl.audioDeviceName
                                color: SettingsCtrl.audioAvailable ? FinnTheme.dim : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }

                            FinnDivider {
                                visible: SettingsCtrl.audioSinks.length > 1
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        // Additional PipeWire sinks selector when multiple outputs exist
                        Repeater {
                            model: SettingsCtrl.audioSinks.length > 1 ? SettingsCtrl.audioSinks : []
                            delegate: Item {
                                width: outputSoundCol.width
                                height: 32

                                Rectangle {
                                    anchors.fill: parent
                                    color: sinkMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                                }

                                Row {
                                    x: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 8

                                    Rectangle {
                                        width: 8
                                        height: 8
                                        radius: 4
                                        color: modelData.isDefault ? FinnTheme.accent : FinnTheme.mute
                                        anchors.verticalCenter: parent.verticalCenter
                                    }

                                    Text {
                                        text: modelData.name
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                        anchors.verticalCenter: parent.verticalCenter
                                    }
                                }

                                Text {
                                    visible: modelData.isDefault
                                    anchors.right: parent.right
                                    anchors.rightMargin: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: "Active"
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

                                FinnDivider {
                                    visible: index < SettingsCtrl.audioSinks.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }

                FinnSquircle {
                    width: parent.width
                    height: 160
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        anchors.fill: parent
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Alert sound"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 14

                                Item {
                                    width: 68
                                    height: 22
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
                                            font.weight: Font.Normal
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
                                    buttonSize: 18
                                    iconSize: 13
                                    radius: 4
                                    iconColor: FinnTheme.withAlpha(FinnTheme.ink, 0.55)
                                    anchors.verticalCenter: parent.verticalCenter
                                    onClicked: SettingsCtrl.previewAlertSound()
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Alert volume"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                FinnIcon {
                                    name: "volume-min"
                                    size: 18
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
                                }
                                FinnIcon {
                                    name: "volume-max"
                                    size: 18
                                    tint: FinnTheme.withAlpha(FinnTheme.ink, 0.50)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Play sound on startup"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnToggle {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                checked: SettingsCtrl.startupSound
                                onToggled: (v) => SettingsCtrl.startupSound = v
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Play UI sound effects"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnToggle {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                checked: SettingsCtrl.uiSounds
                                onToggled: (v) => SettingsCtrl.uiSounds = v
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Play feedback when volume is changed"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnToggle {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                checked: SettingsCtrl.volumeFeedback
                                onToggled: (v) => SettingsCtrl.volumeFeedback = v
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 2b. BATTERY / POWER PAGE
            // ================================================================
            Column {
                id: powerCol
                visible: win.activeNavId === "power"
                width: parent.width
                spacing: 10

                Grid {
                    width: parent.width
                    columns: win.isMobile ? 1 : 2
                    columnSpacing: 10
                    rowSpacing: 10
                    readonly property real cardW: columns === 1 ? width : (width - 10) / 2

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: SettingsCtrl.batteryAvailable ? "Battery level" : "Power source"
                        primaryValue: SettingsCtrl.batteryAvailable
                            ? (SettingsCtrl.batteryPercent + "%")
                            : "Plugged in"
                        mutedSuffix: SettingsCtrl.batteryAvailable
                            ? SettingsCtrl.batteryState
                            : "AC Power"
                        tvMode: win.isTv
                    }

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "Status"
                        primaryValue: SettingsCtrl.batteryAvailable
                            ? (SettingsCtrl.batteryCharging ? "Charging" : (SettingsCtrl.batteryDischarging ? "Discharging" : SettingsCtrl.batteryState))
                            : "No battery"
                        mutedSuffix: SettingsCtrl.batteryAvailable ? "" : "Running on wall power"
                        tvMode: win.isTv
                    }
                }

                FinnSquircle {
                    width: parent.width
                    height: powerGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: powerGroupCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 36

                            Row {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8

                                FinnIcon {
                                    name: SettingsCtrl.batteryIcon
                                    size: 18
                                    tint: (SettingsCtrl.batteryAvailable && !SettingsCtrl.batteryCharging && SettingsCtrl.batteryPercent <= 15)
                                        ? FinnTheme.danger
                                        : FinnTheme.ink
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: SettingsCtrl.batteryText
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            FinnButton {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Refresh"
                                implicitHeight: 22
                                implicitWidth: 62
                                onClicked: SettingsCtrl.refreshHardware()
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 3. APPEARANCE PAGE (Sound & About Unified Language)
            // ================================================================
            Column {
                id: appearanceCol
                visible: win.activeNavId === "appearance"
                width: parent.width
                spacing: 10

                // Theme, Form Factor & Motion in one flush Sound-style group
                FinnSquircle {
                    width: parent.width
                    height: appearanceGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: appearanceGroupCol
                        width: parent.width
                        spacing: 0

                        // Row 1: Appearance (Light / Dark)
                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Appearance"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                FinnButton {
                                    text: "Light"
                                    implicitHeight: 22
                                    implicitWidth: 52
                                    checked: !FinnTheme.dark
                                    onClicked: FinnTheme.setDark(false)
                                }
                                FinnButton {
                                    text: "Dark"
                                    implicitHeight: 22
                                    implicitWidth: 52
                                    checked: FinnTheme.dark
                                    onClicked: FinnTheme.setDark(true)
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Row 2: Form factor
                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Form factor"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                Repeater {
                                    model: [
                                        { id: "auto", label: "Auto" },
                                        { id: "desktop", label: "Desktop" },
                                        { id: "tablet", label: "Tablet" },
                                        { id: "mobile", label: "Mobile" },
                                        { id: "tv", label: "TV" }
                                    ]
                                    delegate: FinnButton {
                                        text: modelData.label
                                        implicitHeight: 22
                                        implicitWidth: 54
                                        checked: FinnTheme.formFactorSetting === modelData.id
                                        onClicked: {
                                            FinnTheme.setFormFactor(modelData.id)
                                            win.showToast("Form factor set to " + modelData.label, "success")
                                        }
                                    }
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Row 3: Reduce motion
                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Reduce motion"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnToggle {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                checked: FinnTheme.reducedMotion
                                onToggled: (v) => FinnTheme.setReducedMotion(v)
                            }
                        }
                    }
                }

                // Wallpapers bento group
                FinnSquircle {
                    width: parent.width
                    height: wpGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: wpGroupCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Wallpaper"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.availableWallpapers.length + " available"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: wpFlow.implicitHeight + 20

                            Flow {
                                id: wpFlow
                                x: 10
                                y: 10
                                width: parent.width - 20
                                spacing: 10

                                Repeater {
                                    model: SettingsCtrl.availableWallpapers
                                    delegate: Column {
                                        width: 152
                                        spacing: 6
                                        readonly property bool isDesktop: SettingsCtrl.wallpaperPath === modelData.path
                                        readonly property bool isLock: SettingsCtrl.lockWallpaperPath === modelData.path

                                        Rectangle {
                                            width: 152
                                            height: 92
                                            radius: 6
                                            clip: true
                                            color: FinnTheme.surfaceInput
                                            border.color: (isDesktop || isLock) ? FinnTheme.accent : win.groupBorder
                                            border.width: (isDesktop || isLock) ? 1.5 : 0.5

                                            Image {
                                                anchors.fill: parent
                                                anchors.margins: 1
                                                source: modelData.url
                                                fillMode: Image.PreserveAspectCrop
                                                asynchronous: true
                                            }
                                        }

                                        Row {
                                            width: parent.width
                                            spacing: 4

                                            FinnButton {
                                                text: isDesktop ? "Desktop" : "Desktop"
                                                checked: isDesktop
                                                implicitHeight: 22
                                                implicitWidth: 74
                                                onClicked: SettingsCtrl.applyWallpaper(modelData.path)
                                            }
                                            FinnButton {
                                                text: "Lock"
                                                checked: isLock
                                                implicitHeight: 22
                                                implicitWidth: 74
                                                onClicked: SettingsCtrl.applyLockWallpaper(modelData.path)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 4. DISPLAY PAGE (Bento Summary + Resolution + Refresh Rate + Brightness)
            // ================================================================
            Column {
                id: displaysCol
                visible: win.activeNavId === "displays"
                width: parent.width
                spacing: 10

                // About-style 2-column bento summary
                Grid {
                    width: parent.width
                    columns: win.isMobile ? 1 : 2
                    columnSpacing: 10
                    rowSpacing: 10
                    readonly property real cardW: columns === 1 ? width : (width - 10) / 2

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "Resolution"
                        primaryValue: SettingsCtrl.currentResolution
                        tvMode: win.isTv
                    }

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "Refresh rate"
                        primaryValue: SettingsCtrl.currentRefreshRate + " Hz"
                        tvMode: win.isTv
                    }
                }

                // Sound-style grouped Display settings
                FinnSquircle {
                    width: parent.width
                    height: displayGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: displayGroupCol
                        width: parent.width
                        spacing: 0

                        // Row 1: Resolution picker
                        Item {
                            width: parent.width
                            height: Math.max(32, resFlow.implicitHeight + 16)

                            Text {
                                x: 10
                                y: 9
                                text: "Resolution"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Flow {
                                id: resFlow
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.max(180, parent.width - 110)
                                layoutDirection: Qt.RightToLeft
                                spacing: 4

                                Repeater {
                                    model: SettingsCtrl.availableResolutions
                                    delegate: FinnButton {
                                        text: modelData
                                        checked: SettingsCtrl.currentResolution === modelData
                                        implicitHeight: 22
                                        implicitWidth: 78
                                        onClicked: SettingsCtrl.applyResolution(modelData)
                                    }
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Row 2: Refresh rate picker
                        Item {
                            width: parent.width
                            height: Math.max(32, hzFlow.implicitHeight + 12)

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Refresh rate"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Flow {
                                id: hzFlow
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.max(160, parent.width - 110)
                                layoutDirection: Qt.RightToLeft
                                spacing: 4

                                Repeater {
                                    model: SettingsCtrl.availableRefreshRates
                                    delegate: FinnButton {
                                        text: modelData + " Hz"
                                        checked: SettingsCtrl.currentRefreshRate === modelData
                                        implicitHeight: 22
                                        implicitWidth: 58
                                        onClicked: SettingsCtrl.applyRefreshRate(modelData)
                                    }
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Row 3: Brightness (exact Sound volume slider layout)
                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.brightnessAvailable
                                    ? (SettingsCtrl.brightnessDevice.length > 0 ? "Brightness (" + SettingsCtrl.brightnessDevice + ")" : "Brightness")
                                    : "Brightness (no backlight)"
                                color: SettingsCtrl.brightnessAvailable ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                FinnIcon {
                                    name: "sun-01"
                                    size: 16
                                    tint: FinnTheme.withAlpha(FinnTheme.ink, SettingsCtrl.brightnessAvailable ? 0.50 : 0.25)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                FinnSlider {
                                    width: 150
                                    height: 18
                                    mode: "compact"
                                    enabled: SettingsCtrl.brightnessAvailable
                                    value: SettingsCtrl.brightnessAvailable ? SettingsCtrl.brightness : 0.0
                                    onMoved: (v) => SettingsCtrl.setBrightnessLevel(v)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                FinnIcon {
                                    name: "sun-03"
                                    size: 16
                                    tint: FinnTheme.withAlpha(FinnTheme.ink, SettingsCtrl.brightnessAvailable ? 0.50 : 0.25)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 5. WI-FI PAGE (Sound-style grouped toggle + real SSID list)
            // ================================================================
            Column {
                id: wifiCol
                visible: win.activeNavId === "wifi"
                width: parent.width
                spacing: 10

                property string pendingSsid: ""

                FinnSquircle {
                    width: parent.width
                    height: wifiTopCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: wifiTopCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Wi-Fi"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8

                                Text {
                                    text: SettingsCtrl.wifiSsid
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                FinnToggle {
                                    enabled: SettingsCtrl.wifiAvailable
                                    checked: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled
                                    onToggled: SettingsCtrl.toggleWifi()
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            FinnDivider {
                                visible: SettingsCtrl.wifiAvailable || SettingsCtrl.wiredConnected
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        Item {
                            visible: SettingsCtrl.wifiAvailable
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Available networks"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnButton {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Scan"
                                implicitHeight: 22
                                implicitWidth: 52
                                enabled: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled
                                onClicked: SettingsCtrl.scanWifi()
                            }
                        }

                        // Helpful link to Network when no Wi-Fi adapter exists
                        Item {
                            visible: !SettingsCtrl.wifiAvailable && SettingsCtrl.wiredConnected
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Wired connection active (" + SettingsCtrl.wiredLabel + ")"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnButton {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Network"
                                implicitHeight: 22
                                implicitWidth: 68
                                onClicked: win.activeNavId = "network"
                            }
                        }
                    }
                }

                // Inline password prompt for secured SSID
                FinnSquircle {
                    visible: wifiCol.pendingSsid.length > 0
                    width: parent.width
                    height: 64
                    radius: 6
                    color: win.groupBg
                    borderColor: FinnTheme.accent
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        anchors.fill: parent
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Password for " + wifiCol.pendingSsid
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                FinnButton {
                                    text: "Cancel"
                                    implicitHeight: 22
                                    implicitWidth: 56
                                    onClicked: { wifiCol.pendingSsid = ""; wifiPassInput.text = "" }
                                }
                                FinnButton {
                                    text: "Connect"
                                    variant: "primary"
                                    implicitHeight: 22
                                    implicitWidth: 64
                                    onClicked: {
                                        SettingsCtrl.connectWifi(wifiCol.pendingSsid, wifiPassInput.text)
                                        wifiCol.pendingSsid = ""
                                        wifiPassInput.text = ""
                                    }
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            TextInput {
                                id: wifiPassInput
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                verticalAlignment: TextInput.AlignVCenter
                                echoMode: TextInput.Password
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                clip: true
                                onAccepted: {
                                    SettingsCtrl.connectWifi(wifiCol.pendingSsid, text)
                                    wifiCol.pendingSsid = ""
                                    text = ""
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: "Enter Wi-Fi password"
                                    color: FinnTheme.mute
                                    font: parent.font
                                    visible: parent.text.length === 0
                                }
                            }
                        }
                    }
                }

                // Real discovered Wi-Fi networks list
                FinnSquircle {
                    visible: SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled && SettingsCtrl.wifiNetworks.length > 0
                    width: parent.width
                    height: wifiListCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: wifiListCol
                        width: parent.width
                        spacing: 0

                        Repeater {
                            model: SettingsCtrl.wifiNetworks
                            delegate: Item {
                                width: wifiListCol.width
                                height: 32

                                Text {
                                    x: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: modelData.ssid
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                }

                                Row {
                                    anchors.right: parent.right
                                    anchors.rightMargin: 7
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 8

                                    Text {
                                        text: (modelData.secured ? "Secured · " : "Open · ") + modelData.strength + "%"
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: Font.Normal
                                        anchors.verticalCenter: parent.verticalCenter
                                    }

                                    FinnButton {
                                        text: modelData.active ? "Connected" : "Connect"
                                        checked: modelData.active
                                        implicitHeight: 22
                                        implicitWidth: 68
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

                                FinnDivider {
                                    visible: index < SettingsCtrl.wifiNetworks.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 6. NETWORK PAGE (Dedicated: Ethernet, Interfaces, IPv4, DNS)
            // ================================================================
            Column {
                id: networkCol
                visible: win.activeNavId === "network"
                width: parent.width
                spacing: 10

                // About-style 2-column bento summary
                Grid {
                    width: parent.width
                    columns: win.isMobile ? 1 : 2
                    columnSpacing: 10
                    rowSpacing: 10
                    readonly property real cardW: columns === 1 ? width : (width - 10) / 2

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "Status"
                        primaryValue: SettingsCtrl.wiredConnected
                                      ? "Ethernet"
                                      : (SettingsCtrl.wifiAvailable && SettingsCtrl.wifiEnabled && SettingsCtrl.wifiSsid !== "Not connected" && SettingsCtrl.wifiSsid !== "Off"
                                         ? "Wi-Fi"
                                         : (SettingsCtrl.ipv4Summary.length > 0 ? "Connected" : "Offline"))
                        mutedSuffix: SettingsCtrl.wiredConnected
                                     ? SettingsCtrl.wiredLabel
                                     : (SettingsCtrl.wifiAvailable ? SettingsCtrl.wifiSsid : "")
                        tvMode: win.isTv
                    }

                    FinnStatCard {
                        width: parent.cardW
                        height: win.isTv ? 88 : 70
                        label: "IPv4 address"
                        primaryValue: SettingsCtrl.ipv4Summary.length > 0 ? SettingsCtrl.ipv4Summary : "Unavailable"
                        tvMode: win.isTv
                    }
                }

                // All real network interfaces (Ethernet, Wi-Fi, Virtual)
                FinnSquircle {
                    width: parent.width
                    height: netIfaceCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: netIfaceCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Interfaces"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnButton {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Refresh"
                                implicitHeight: 22
                                implicitWidth: 62
                                onClicked: SettingsCtrl.refreshHardware()
                            }

                            FinnDivider {
                                visible: SettingsCtrl.networkInterfaces.length > 0
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        Item {
                            visible: SettingsCtrl.networkInterfaces.length === 0
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "No active network interfaces detected"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }
                        }

                        Repeater {
                            model: SettingsCtrl.networkInterfaces
                            delegate: Item {
                                width: netIfaceCol.width
                                height: 42

                                FinnIcon {
                                    x: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    name: modelData.type === "Ethernet" ? "ethernet" : (modelData.type === "Wi-Fi" ? "wifi" : "globe")
                                    size: 18
                                    tint: modelData.connected ? FinnTheme.accent : FinnTheme.mute
                                }

                                Column {
                                    x: 36
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 1

                                    Row {
                                        spacing: 6
                                        Text {
                                            text: modelData.type + " (" + modelData.name + ")"
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 12
                                            font.weight: Font.Normal
                                        }
                                        Text {
                                            visible: modelData.speed.length > 0
                                            text: modelData.speed
                                            color: FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: Font.Normal
                                        }
                                    }

                                    Text {
                                        text: (modelData.ipv4.length > 0 ? modelData.ipv4 : "No IPv4") +
                                              (modelData.mac.length > 0 ? "  ·  " + modelData.mac : "")
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: Font.Normal
                                    }
                                }

                                FinnBadge {
                                    anchors.right: parent.right
                                    anchors.rightMargin: 7
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: modelData.connected ? "Connected" : (modelData.up ? "Link up" : "Disconnected")
                                    tone: modelData.connected ? "success" : "neutral"
                                }

                                FinnDivider {
                                    visible: index < SettingsCtrl.networkInterfaces.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }

                // Network details group (DNS, NetworkManager, Wi-Fi adapter state)
                FinnSquircle {
                    width: parent.width
                    height: netDetailsCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: netDetailsCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "DNS servers"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.dnsSummary
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "NetworkManager"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.nmRunning ? "Running" : "Not running"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Wi-Fi adapter"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Text {
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.wifiAvailable ? SettingsCtrl.wifiSsid : "Not present"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 7. BLUETOOTH PAGE (Sound-style grouped toggle + device list)
            // ================================================================
            Column {
                id: btCol
                visible: win.activeNavId === "bluetooth"
                width: parent.width
                spacing: 10

                FinnSquircle {
                    width: parent.width
                    height: 32
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Item {
                        anchors.fill: parent

                        Text {
                            x: 10
                            anchors.verticalCenter: parent.verticalCenter
                            text: "Bluetooth"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Normal
                        }

                        Row {
                            anchors.right: parent.right
                            anchors.rightMargin: 7
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            Text {
                                text: SettingsCtrl.bluetoothSubtitle
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            FinnToggle {
                                enabled: SettingsCtrl.bluetoothAvailable
                                checked: SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled
                                onToggled: SettingsCtrl.toggleBluetooth()
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }
                    }
                }

                // Real Bluetooth devices list when available & powered
                FinnSquircle {
                    visible: SettingsCtrl.bluetoothAvailable && SettingsCtrl.bluetoothEnabled
                    width: parent.width
                    height: btDevicesCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: btDevicesCol
                        width: parent.width
                        spacing: 0

                        Item {
                            visible: SettingsCtrl.bluetoothDevices.length === 0
                            width: parent.width
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "No paired Bluetooth devices"
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }
                        }

                        Repeater {
                            model: SettingsCtrl.bluetoothDevices
                            delegate: Item {
                                width: btDevicesCol.width
                                height: 32

                                Text {
                                    x: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: modelData.name.length > 0 ? modelData.name : modelData.address
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                }

                                Row {
                                    anchors.right: parent.right
                                    anchors.rightMargin: 7
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 8

                                    Text {
                                        text: modelData.connected ? "Connected" : (modelData.paired ? "Paired" : "Available")
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: Font.Normal
                                        anchors.verticalCenter: parent.verticalCenter
                                    }

                                    FinnButton {
                                        text: modelData.connected ? "Disconnect" : "Connect"
                                        implicitHeight: 22
                                        implicitWidth: 74
                                        anchors.verticalCenter: parent.verticalCenter
                                        onClicked: SettingsCtrl.toggleBluetoothDevice(modelData.address, !modelData.connected)
                                    }
                                }

                                FinnDivider {
                                    visible: index < SettingsCtrl.bluetoothDevices.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 8. USERS & ACCOUNTS PAGE (Sound-style grouped rows & forms)
            // ================================================================
            Column {
                id: usersCol
                visible: win.activeNavId === "users"
                width: parent.width
                spacing: 10

                property bool showAddForm: false
                property string passwdTarget: ""
                property string deleteTarget: ""

                // Accounts grouped list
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
                            height: 32

                            Text {
                                x: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Accounts"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                            }

                            Row {
                                anchors.right: parent.right
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 4

                                FinnButton {
                                    text: usersCol.showAddForm ? "Close" : "Add user"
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
                                    text: "Refresh"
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
                                height: 42

                                Row {
                                    x: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 8

                                    Rectangle {
                                        width: 24
                                        height: 24
                                        radius: 12
                                        color: modelData.isCurrent ? FinnTheme.accent : FinnTheme.surfaceInput
                                        border.color: win.groupBorder
                                        border.width: modelData.isCurrent ? 0 : 0.5
                                        anchors.verticalCenter: parent.verticalCenter

                                        Text {
                                            anchors.centerIn: parent
                                            text: (modelData.displayName.length > 0 ? modelData.displayName : modelData.username).charAt(0).toUpperCase()
                                            color: modelData.isCurrent ? "#FFFFFF" : FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: Font.Normal
                                        }
                                    }

                                    Column {
                                        anchors.verticalCenter: parent.verticalCenter
                                        spacing: 1

                                        Text {
                                            text: modelData.displayName
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 12
                                            font.weight: Font.Normal
                                        }

                                        Text {
                                            text: "@" + modelData.username +
                                                  (modelData.isCurrent ? " · Current" : "") +
                                                  (modelData.isAdmin ? " · Admin" : " · Standard")
                                            color: FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 11
                                            font.weight: Font.Normal
                                        }
                                    }
                                }

                                Row {
                                    anchors.right: parent.right
                                    anchors.rightMargin: 7
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 4

                                    FinnButton {
                                        text: "Password"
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
                                        text: "Remove"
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

                // Inline Add User grouped form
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
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "New user"; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Full name"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: addFullName
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "e.g. Alex Rivera"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Username"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: addUsername
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "lowercase, no spaces"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: addPassword
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Enter password"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Administrator"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnToggle {
                                id: addIsAdmin
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                checked: false
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width
                            height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Admin password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: addAdminPw
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Required to authorize"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width
                            height: 32
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton {
                                    text: "Cancel"
                                    implicitHeight: 22; implicitWidth: 56
                                    onClicked: usersCol.showAddForm = false
                                }
                                FinnButton {
                                    text: SettingsCtrl.userActionBusy ? "Creating..." : "Create"
                                    variant: "primary"
                                    implicitHeight: 22; implicitWidth: 68
                                    enabled: !SettingsCtrl.userActionBusy
                                    onClicked: {
                                        SettingsCtrl.createUser(addFullName.text, addUsername.text, addPassword.text, addIsAdmin.checked, addAdminPw.text)
                                        addFullName.text = ""; addUsername.text = ""; addPassword.text = ""; addAdminPw.text = ""
                                        usersCol.showAddForm = false
                                    }
                                }
                            }
                        }
                    }
                }

                // Inline Change Password grouped form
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
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Change password for @" + usersCol.passwdTarget; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "New password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: pwNewInput
                                anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Enter new password"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Admin password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: pwAdminInput
                                anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Required to authorize"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton { text: "Cancel"; implicitHeight: 22; implicitWidth: 56; onClicked: usersCol.passwdTarget = "" }
                                FinnButton {
                                    text: "Save"; variant: "primary"; implicitHeight: 22; implicitWidth: 56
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

                // Inline Remove User confirmation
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
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Remove @" + usersCol.deleteTarget + " and home directory?"; color: FinnTheme.danger; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            visible: SettingsCtrl.sudoPasswordRequired
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Admin password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: delAdminInput
                                anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Required to authorize"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                FinnButton { text: "Cancel"; implicitHeight: 22; implicitWidth: 56; onClicked: usersCol.deleteTarget = "" }
                                FinnButton {
                                    text: "Remove"; variant: "danger"; implicitHeight: 22; implicitWidth: 64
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
            // 9. GENERAL PAGE (Completely redesigned to Sound & About style)
            // ================================================================
            Column {
                id: generalCol
                visible: win.activeNavId === "privacy" || win.activeNavId === "general"
                width: parent.width
                spacing: 10

                // System & Updates group
                FinnSquircle {
                    width: parent.width
                    height: genSysCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: genSysCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Device name"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Text { anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: SettingsCtrl.deviceName; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Hostname"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Text { anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: SettingsCtrl.hostname; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Software Update"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 8
                                Text { text: SettingsCtrl.updateStatus; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal; anchors.verticalCenter: parent.verticalCenter }
                                FinnButton { text: "Open"; implicitHeight: 22; implicitWidth: 50; onClicked: win.activeNavId = "updates" }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Compatibility runtimes"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnButton { anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter; text: "Open"; implicitHeight: 22; implicitWidth: 50; onClicked: win.activeNavId = "compat" }
                        }
                    }
                }

                // Security & Lock group
                FinnSquircle {
                    width: parent.width
                    height: genSecCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: genSecCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Auto-lock after inactivity"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 4
                                Repeater {
                                    model: [
                                        { m: 0, l: "Never" },
                                        { m: 2, l: "2m" },
                                        { m: 5, l: "5m" },
                                        { m: 15, l: "15m" }
                                    ]
                                    delegate: FinnButton {
                                        text: modelData.l
                                        checked: SettingsCtrl.autoLockMinutes === modelData.m
                                        implicitHeight: 22
                                        implicitWidth: 44
                                        onClicked: SettingsCtrl.autoLockMinutes = modelData.m
                                    }
                                }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Lock screen wallpaper"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Row {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                spacing: 8
                                Text {
                                    text: SettingsCtrl.lockWallpaperPath.length > 0 ? SettingsCtrl.lockWallpaperPath.split("/").pop() : "Default"
                                    color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                                FinnButton { text: "Change"; implicitHeight: 22; implicitWidth: 58; onClicked: win.activeNavId = "appearance" }
                            }
                        }
                    }
                }
            }

            // ================================================================
            // 10. SOFTWARE UPDATE PAGE
            // ================================================================
            Column {
                id: updatesCol
                visible: win.activeNavId === "updates"
                width: parent.width
                spacing: 10

                FinnHeroCard {
                    width: parent.width
                    title: SettingsCtrl.osName + " " + SettingsCtrl.osVersion
                    subtitle: SettingsCtrl.updateStatus
                    actionText: SettingsCtrl.updateChecking ? "Checking..." : "Check now"
                    tvMode: win.isTv
                    onActionClicked: SettingsCtrl.checkForUpdates()
                }

                FinnSquircle {
                    width: parent.width
                    height: updGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: updGroupCol
                        width: parent.width
                        spacing: 0

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Channel"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Text { anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter; text: SettingsCtrl.updateChannel; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Signing key"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            Text {
                                anchors.right: parent.right; anchors.rightMargin: 10; anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.updateKeyProvisioned ? "Provisioned" : "Not provisioned (local build)"
                                color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal
                            }
                            FinnDivider {
                                visible: SettingsCtrl.updateDetail.length > 0 || SettingsCtrl.updateAvailable
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        Item {
                            visible: SettingsCtrl.updateDetail.length > 0
                            width: parent.width
                            height: Math.max(32, updDetailTxt.implicitHeight + 14)

                            Text {
                                id: updDetailTxt
                                anchors.left: parent.left; anchors.leftMargin: 10
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.updateDetail
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Normal
                                wrapMode: Text.WordWrap
                            }

                            FinnDivider {
                                visible: SettingsCtrl.updateAvailable
                                anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                            }
                        }

                        Item {
                            id: updInstallRow
                            visible: SettingsCtrl.updateAvailable
                            width: parent.width; height: 32

                            Text {
                                x: 10; anchors.verticalCenter: parent.verticalCenter
                                text: "FinnOS " + SettingsCtrl.availableVersion + " ready"
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal
                            }

                            FinnButton {
                                anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                text: SettingsCtrl.updateApplying ? "Installing..." : "Install"
                                variant: "primary"
                                implicitHeight: 22; implicitWidth: 68
                                enabled: !SettingsCtrl.updateApplying
                                onClicked: {
                                    if (SettingsCtrl.sudoPasswordRequired && updAdminPw.text.length === 0) {
                                        updumsg.visible = true
                                    } else {
                                        updumsg.visible = false
                                        SettingsCtrl.applyUpdate(updAdminPw.text)
                                        updAdminPw.text = ""
                                    }
                                }
                            }
                        }

                        Item {
                            visible: SettingsCtrl.updateAvailable && SettingsCtrl.sudoPasswordRequired
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Admin password"; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                            TextInput {
                                id: updAdminPw
                                anchors.right: parent.right; anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.min(260, parent.width * 0.55)
                                horizontalAlignment: TextInput.AlignRight
                                echoMode: TextInput.Password
                                color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                                Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: "Required to install"; color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                            }
                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        Item {
                            id: updumsg
                            visible: false
                            width: parent.width; height: 32
                            Text { x: 10; anchors.verticalCenter: parent.verticalCenter; text: "Enter your administrator password above to install"; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; font.weight: Font.Normal }
                        }
                    }
                }
            }

            // ================================================================
            // 11. COMPATIBILITY RUNTIMES PAGE
            // ================================================================
            Column {
                id: compatCol
                visible: win.activeNavId === "compat"
                width: parent.width
                spacing: 10

                FinnSquircle {
                    width: parent.width
                    height: compatGroupCol.implicitHeight
                    radius: 6
                    color: win.groupBg
                    borderColor: win.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: compatGroupCol
                        width: parent.width
                        spacing: 0

                        Repeater {
                            model: SettingsCtrl.compatRuntimes
                            delegate: Item {
                                width: compatGroupCol.width
                                height: 42

                                Column {
                                    x: 10; anchors.verticalCenter: parent.verticalCenter
                                    spacing: 1
                                    Text { text: modelData.name; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                                    Text { text: modelData.description; color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; font.weight: Font.Normal }
                                }

                                FinnBadge {
                                    anchors.right: parent.right; anchors.rightMargin: 7; anchors.verticalCenter: parent.verticalCenter
                                    text: modelData.status
                                    tone: modelData.available ? "success" : "neutral"
                                }

                                FinnDivider {
                                    visible: index < SettingsCtrl.compatRuntimes.length - 1
                                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
