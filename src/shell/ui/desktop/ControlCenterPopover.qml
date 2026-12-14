import QtQuick
import FinnUI 1.0

// Exact Figma Control Center (11:19 / 11:216: 444x256, r=12):
// - Top-left: Network (Wi-Fi/Ethernet, 211x42 or 211x94) & Bluetooth (211x42) toggle tiles
// - Top-right: Media Control card (211x94, 82x82 art well, clamped progress bar, transport buttons)
// - Middle: Full-width Brightness (432x38) & Volume (432x38) pill sliders with live readouts
// - Bottom: 50px frosted footer bar at y=206 with Battery/Power status, Dark/Light toggle,
//   Appearance settings, and System Settings (settings-03).
Item {
    id: root
    property bool shown: false

    readonly property color hoverClear: FinnTheme.withAlpha(FinnTheme.surfaceHover, 0.0)
    readonly property int brightnessPct: ShellCorona.brightnessAvailable
        ? Math.round(Math.max(0.0, Math.min(1.0, ShellCorona.brightnessLevel)) * 100)
        : 0
    readonly property int volumePct: ShellCorona.audioAvailable
        ? Math.round(Math.max(0.0, Math.min(1.0, ShellCorona.volumeLevel)) * 100)
        : 0
    readonly property real clampedMediaProgress: Math.max(0.0, Math.min(1.0, ShellCorona.mediaProgress))

    width: 444
    height: 256
    enabled: shown
    focus: shown
    visible: openSpring.value > 0.01
    opacity: Math.max(0.0, Math.min(1.0, openSpring.value))
    transform: Translate { y: (1.0 - openSpring.value) * 10 }
    scale: 0.975 + 0.025 * openSpring.value

    Accessible.role: Accessible.Pane
    Accessible.name: qsTranslate("FinnOS", "Quick Settings")

    FinnSpring {
        id: openSpring
        preset: "popover"
        onValueChanged: {
            const topLeft = root.mapToItem(null, 0, 0)
            const bottomRight = root.mapToItem(null, root.width, root.height)
            const scale = Math.abs(bottomRight.x - topLeft.x) / root.width
            ShellCorona.setPopoverBlurGeometry("control", topLeft.x, topLeft.y,
                Math.abs(bottomRight.x - topLeft.x), Math.abs(bottomRight.y - topLeft.y),
                12 * scale, value)
        }
    }

    // FinnSlider assigns `root.value = v` during pointer/key input, which would
    // sever a declarative binding on `value`. Sync explicitly on every status
    // update so mute, media keys, and Settings changes always stay reflected.
    function syncSliders() {
        brightnessSlider.value = ShellCorona.brightnessAvailable ? ShellCorona.brightnessLevel : 0.0
        volumeSlider.value = (ShellCorona.audioAvailable && !ShellCorona.audioMuted)
            ? ShellCorona.volumeLevel
            : 0.0
    }

    function focusableControls() {
        const candidates = [
            netCard, btCard,
            mediaPrevBtn, mediaPlayBtn, mediaNextBtn,
            brightnessSlider, muteBtn, volumeSlider,
            batteryPill, themeToggleBtn, appearanceBtn, settingsBtn
        ]
        const list = []
        for (let i = 0; i < candidates.length; ++i) {
            const c = candidates[i]
            if (c && c.visible && c.enabled) list.push(c)
        }
        return list
    }

    function focusFirstControl() {
        const list = focusableControls()
        if (list.length > 0) list[0].forceActiveFocus()
        else root.forceActiveFocus()
    }

    function moveFocus(currentItem, delta) {
        const list = focusableControls()
        if (list.length === 0) return
        const idx = list.indexOf(currentItem)
        if (idx < 0) {
            list[delta >= 0 ? 0 : list.length - 1].forceActiveFocus()
            return
        }
        const nextIdx = ((idx + delta) % list.length + list.length) % list.length
        list[nextIdx].forceActiveFocus()
    }

    Connections {
        target: ShellCorona
        function onStatusChanged() {
            root.syncSliders()
        }
    }

    Component.onCompleted: {
        openSpring.snap(shown ? 1.0 : 0.0)
        syncSliders()
    }
    onShownChanged: {
        openSpring.target = shown ? 1.0 : 0.0
        if (shown) {
            syncSliders()
            Qt.callLater(focusFirstControl)
        }
    }

    Keys.onEscapePressed: function(event) {
        ShellCorona.closePanels()
        event.accepted = true
    }

    FinnGlassPanel {
        anchors.fill: parent
        radius: FinnTheme.radiusLg
        shadow: false
        outerShadow: true
        backdropBlur: !ShellCorona.waylandSession

        MouseArea { anchors.fill: parent }

        // Top Grid: Left column (Network + Bluetooth) & Right column (Media Control)
        Item {
            x: 6
            y: 6
            width: 432
            height: 94

            // Network Card (Wi-Fi or Ethernet — expands cleanly when Bluetooth hardware is absent)
            FinnSquircle {
                id: netCard
                x: 0
                y: 0
                width: 211
                height: ShellCorona.bluetoothAvailable ? 42 : 94
                radius: FinnTheme.radiusSm
                activeFocusOnTab: root.shown
                color: netCardMa.containsPress
                    ? FinnTheme.surfacePressed
                    : ((netCardMa.containsMouse || netCard.activeFocus)
                        ? FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.90 : 0.92)
                        : FinnTheme.withAlpha(FinnTheme.tile, 0.76))
                borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : FinnTheme.withAlpha("#000000", 0.06)
                borderWidth: 0.75
                specularRim: true

                Behavior on color {
                    enabled: !FinnTheme.reducedMotion
                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                }

                Accessible.role: ShellCorona.wifiAvailable ? Accessible.CheckBox : Accessible.Button
                Accessible.name: ShellCorona.networkTitle + ", " + ShellCorona.networkSubtitle
                Accessible.description: ShellCorona.wifiAvailable
                    ? qsTranslate("FinnOS", "Toggle Wi-Fi")
                    : qsTranslate("FinnOS", "Open Network Settings")
                Accessible.checked: ShellCorona.wifiAvailable ? ShellCorona.wifiEnabled : ShellCorona.networkActive
                Accessible.onPressAction: ShellCorona.handleNetworkTileClick()

                Keys.onReturnPressed: function(event) { ShellCorona.handleNetworkTileClick(); event.accepted = true }
                Keys.onSpacePressed: function(event) { ShellCorona.handleNetworkTileClick(); event.accepted = true }
                Keys.onTabPressed: function(event) { root.moveFocus(netCard, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(netCard, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }

                FinnFocusRing {
                    anchors.fill: parent
                    anchors.margins: 0
                    shown: netCard.activeFocus
                    radiusValue: FinnTheme.radiusSm
                }

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: ShellCorona.bluetoothAvailable ? 6 : 12
                    anchors.rightMargin: 10
                    spacing: ShellCorona.bluetoothAvailable ? 10 : 12

                    Rectangle {
                        id: netIconBadge
                        width: ShellCorona.bluetoothAvailable ? 30 : 40
                        height: ShellCorona.bluetoothAvailable ? 30 : 40
                        radius: width / 2
                        anchors.verticalCenter: parent.verticalCenter
                        color: ShellCorona.networkActive
                            ? FinnTheme.accent
                            : FinnTheme.mute

                        FinnIcon {
                            anchors.centerIn: parent
                            name: ShellCorona.networkIcon
                            size: ShellCorona.bluetoothAvailable ? 17 : 21
                            tint: "#FFFFFF"
                        }
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(0, parent.width - netIconBadge.width - parent.spacing)
                        spacing: ShellCorona.bluetoothAvailable ? 1 : 3
                        Text {
                            text: ShellCorona.networkTitle
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: ShellCorona.bluetoothAvailable ? 13 : 14
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                        Text {
                            text: ShellCorona.networkSubtitle
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: ShellCorona.bluetoothAvailable ? 11 : 12
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                    }
                }

                MouseArea {
                    id: netCardMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: ShellCorona.handleNetworkTileClick()
                }
            }

            // Bluetooth Card — hidden completely when no Bluetooth adapter is present
            FinnSquircle {
                id: btCard
                visible: ShellCorona.bluetoothAvailable
                enabled: ShellCorona.bluetoothAvailable
                x: 0
                y: 52
                width: 211
                height: 42
                radius: FinnTheme.radiusSm
                activeFocusOnTab: root.shown && visible && enabled
                color: btCardMa.containsPress
                    ? FinnTheme.surfacePressed
                    : ((btCardMa.containsMouse || btCard.activeFocus)
                        ? FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.90 : 0.92)
                        : FinnTheme.withAlpha(FinnTheme.tile, 0.72))
                borderWidth: 0
                specularRim: false

                Behavior on color {
                    enabled: !FinnTheme.reducedMotion
                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                }

                Accessible.role: Accessible.CheckBox
                Accessible.name: qsTranslate("FinnOS", "Bluetooth") + ", " + ShellCorona.bluetoothSubtitle
                Accessible.description: qsTranslate("FinnOS", "Toggle Bluetooth")
                Accessible.checked: ShellCorona.bluetoothAvailable && ShellCorona.bluetoothEnabled
                Accessible.onPressAction: ShellCorona.toggleBluetooth()

                Keys.onReturnPressed: function(event) { ShellCorona.toggleBluetooth(); event.accepted = true }
                Keys.onSpacePressed: function(event) { ShellCorona.toggleBluetooth(); event.accepted = true }
                Keys.onTabPressed: function(event) { root.moveFocus(btCard, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(btCard, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }

                FinnFocusRing {
                    anchors.fill: parent
                    anchors.margins: 0
                    shown: btCard.activeFocus
                    radiusValue: FinnTheme.radiusSm
                }

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 6
                    anchors.rightMargin: 10
                    spacing: 10

                    Rectangle {
                        id: btIconBadge
                        width: 30
                        height: 30
                        radius: 15
                        anchors.verticalCenter: parent.verticalCenter
                        color: ShellCorona.bluetoothAvailable && ShellCorona.bluetoothEnabled
                            ? FinnTheme.accent
                            : FinnTheme.mute

                        FinnIcon {
                            anchors.centerIn: parent
                            name: ShellCorona.bluetoothEnabled ? "bluetooth" : "bluetooth-off"
                            size: 17
                            tint: "#FFFFFF"
                        }
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(0, parent.width - btIconBadge.width - parent.spacing)
                        spacing: 1
                        Text {
                            text: qsTranslate("FinnOS", "Bluetooth")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                        Text {
                            text: ShellCorona.bluetoothSubtitle
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                    }
                }

                MouseArea {
                    id: btCardMa
                    anchors.fill: parent
                    hoverEnabled: true
                    enabled: ShellCorona.bluetoothAvailable
                    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: ShellCorona.toggleBluetooth()
                }
            }

            // Media Control Card (Figma 11:229: 211x94, r=6, borderless)
            FinnSquircle {
                id: mediaCard
                x: 221
                y: 0
                width: 211
                height: 94
                radius: FinnTheme.radiusSm
                color: FinnTheme.withAlpha(FinnTheme.tile, 0.76)
                borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : FinnTheme.withAlpha("#000000", 0.06)
                borderWidth: 0.75
                specularRim: true

                Accessible.role: Accessible.Grouping
                Accessible.name: qsTranslate("FinnOS", "Media playback")

                // 82x82 Album Art Well (Figma 11:266)
                Rectangle {
                    x: 6
                    y: 6
                    width: 82
                    height: 82
                    radius: FinnTheme.radiusXs
                    color: ShellCorona.mediaPlaying
                        ? FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.22 : 0.14)
                        : FinnTheme.surfaceInput

                    FinnIcon {
                        anchors.centerIn: parent
                        name: ShellCorona.mediaPlaying ? "play" : "volume-02"
                        size: 26
                        tint: ShellCorona.mediaPlaying ? FinnTheme.accent : FinnTheme.mute
                    }
                }

                Column {
                    x: 96
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 96 - 8
                    spacing: 5

                    Text {
                        text: ShellCorona.mediaTitle
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        elide: Text.ElideRight
                        maximumLineCount: 1
                        width: parent.width
                    }

                    Text {
                        text: ShellCorona.mediaArtist.length > 0
                            ? ShellCorona.mediaArtist
                            : (ShellCorona.mediaAvailable
                                ? (ShellCorona.mediaPlaying ? qsTranslate("FinnOS", "Playing") : qsTranslate("FinnOS", "Paused"))
                                : qsTranslate("FinnOS", "Idle"))
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        elide: Text.ElideRight
                        maximumLineCount: 1
                        width: parent.width
                    }

                    // Progress track (clamped to [0, 1])
                    Rectangle {
                        width: parent.width
                        height: 4
                        radius: 2
                        clip: true
                        color: FinnTheme.withAlpha(FinnTheme.ink, 0.20)
                        Rectangle {
                            width: Math.round(parent.width * root.clampedMediaProgress)
                            height: parent.height
                            radius: 2
                            color: ShellCorona.mediaPlaying ? FinnTheme.accent : FinnTheme.ink
                        }
                    }

                    // Transport buttons (Figma 16:11, 16:2, 16:8)
                    Row {
                        spacing: 12
                        anchors.horizontalCenter: parent.horizontalCenter
                        opacity: ShellCorona.mediaAvailable ? 1.0 : 0.40

                        FinnIconButton {
                            id: mediaPrevBtn
                            iconName: "backward"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            tooltipText: qsTranslate("FinnOS", "Previous track")
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTranslate("FinnOS", "Previous track")
                            Accessible.onPressAction: ShellCorona.mediaPrev()
                            Keys.onTabPressed: function(event) { root.moveFocus(mediaPrevBtn, 1); event.accepted = true }
                            Keys.onBacktabPressed: function(event) { root.moveFocus(mediaPrevBtn, -1); event.accepted = true }
                            Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                            onClicked: ShellCorona.mediaPrev()
                        }
                        FinnIconButton {
                            id: mediaPlayBtn
                            iconName: ShellCorona.mediaPlaying ? "pause" : "play"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            tooltipText: ShellCorona.mediaPlaying
                                ? qsTranslate("FinnOS", "Pause")
                                : qsTranslate("FinnOS", "Play")
                            Accessible.role: Accessible.Button
                            Accessible.name: ShellCorona.mediaPlaying
                                ? qsTranslate("FinnOS", "Pause")
                                : qsTranslate("FinnOS", "Play")
                            Accessible.onPressAction: ShellCorona.mediaPlayPause()
                            Keys.onTabPressed: function(event) { root.moveFocus(mediaPlayBtn, 1); event.accepted = true }
                            Keys.onBacktabPressed: function(event) { root.moveFocus(mediaPlayBtn, -1); event.accepted = true }
                            Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                            onClicked: ShellCorona.mediaPlayPause()
                        }
                        FinnIconButton {
                            id: mediaNextBtn
                            iconName: "forward"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            tooltipText: qsTranslate("FinnOS", "Next track")
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTranslate("FinnOS", "Next track")
                            Accessible.onPressAction: ShellCorona.mediaNext()
                            Keys.onTabPressed: function(event) { root.moveFocus(mediaNextBtn, 1); event.accepted = true }
                            Keys.onBacktabPressed: function(event) { root.moveFocus(mediaNextBtn, -1); event.accepted = true }
                            Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                            onClicked: ShellCorona.mediaNext()
                        }
                    }
                }
            }
        }

        // Brightness Pill Slider (x=6, y=110, 432x38) with honest live level / unavailable badge
        Item {
            x: 6
            y: 110
            width: 432
            height: 38

            FinnSlider {
                id: brightnessSlider
                anchors.fill: parent
                mode: "pill"
                iconName: "sun-dim"
                enabled: ShellCorona.brightnessAvailable
                Accessible.role: Accessible.Slider
                Accessible.name: qsTranslate("FinnOS", "Brightness")
                Accessible.description: ShellCorona.brightnessAvailable
                    ? qsTranslate("FinnOS", "%1%").arg(root.brightnessPct)
                    : qsTranslate("FinnOS", "Brightness unavailable")
                Keys.onTabPressed: function(event) { root.moveFocus(brightnessSlider, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(brightnessSlider, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                onMoved: (v) => ShellCorona.setBrightness(v)
            }

            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                width: brightReadout.implicitWidth + 12
                height: 22
                radius: 11
                color: FinnTheme.withAlpha("#0F141A", ShellCorona.brightnessAvailable ? 0.52 : 0.36)

                Text {
                    id: brightReadout
                    anchors.centerIn: parent
                    text: ShellCorona.brightnessAvailable
                        ? (root.brightnessPct + "%")
                        : qsTranslate("FinnOS", "Unavailable")
                    color: "#FFFFFF"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                }
            }
        }

        // Volume Pill Slider (x=6, y=158, 432x38) with accessible mute button & live readout
        Item {
            x: 6
            y: 158
            width: 432
            height: 38

            FinnSlider {
                id: volumeSlider
                anchors.fill: parent
                mode: "pill"
                iconName: ShellCorona.volumeIcon
                enabled: ShellCorona.audioAvailable
                Accessible.role: Accessible.Slider
                Accessible.name: qsTranslate("FinnOS", "Output volume")
                Accessible.description: !ShellCorona.audioAvailable
                    ? qsTranslate("FinnOS", "Audio service unavailable")
                    : (ShellCorona.audioMuted
                        ? qsTranslate("FinnOS", "Muted")
                        : qsTranslate("FinnOS", "%1%").arg(root.volumePct))
                Keys.onTabPressed: function(event) { root.moveFocus(volumeSlider, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(volumeSlider, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                Keys.onPressed: function(event) {
                    if (event.key === Qt.Key_M || event.key === Qt.Key_VolumeMute) {
                        ShellCorona.toggleMute()
                        event.accepted = true
                    }
                }
                onMoved: (v) => ShellCorona.setVolume(v)
            }

            // Accessible mute toggle button aligned over the embedded speaker icon
            Item {
                id: muteBtn
                x: 0
                y: 0
                width: 38
                height: 38
                enabled: ShellCorona.audioAvailable
                activeFocusOnTab: root.shown && enabled

                Accessible.role: Accessible.Button
                Accessible.name: ShellCorona.audioMuted
                    ? qsTranslate("FinnOS", "Unmute")
                    : qsTranslate("FinnOS", "Mute")
                Accessible.description: ShellCorona.audioDeviceName.length > 0
                    ? ShellCorona.audioDeviceName
                    : qsTranslate("FinnOS", "Toggle audio mute")
                Accessible.checked: ShellCorona.audioMuted
                Accessible.onPressAction: ShellCorona.toggleMute()

                Keys.onReturnPressed: function(event) { ShellCorona.toggleMute(); event.accepted = true }
                Keys.onSpacePressed: function(event) { ShellCorona.toggleMute(); event.accepted = true }
                Keys.onTabPressed: function(event) { root.moveFocus(muteBtn, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(muteBtn, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }

                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 3
                    radius: height / 2
                    color: muteMa.containsPress
                        ? FinnTheme.withAlpha("#0F141A", 0.16)
                        : ((muteMa.containsMouse || muteBtn.activeFocus)
                            ? FinnTheme.withAlpha("#0F141A", 0.08)
                            : "transparent")

                    Behavior on color {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                }

                FinnFocusRing {
                    anchors.fill: parent
                    anchors.margins: 0
                    shown: muteBtn.activeFocus
                    radiusValue: 19
                }

                MouseArea {
                    id: muteMa
                    anchors.fill: parent
                    enabled: ShellCorona.audioAvailable
                    hoverEnabled: true
                    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: ShellCorona.toggleMute()
                }
            }

            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                width: volReadout.implicitWidth + 12
                height: 22
                radius: 11
                color: FinnTheme.withAlpha("#0F141A", ShellCorona.audioAvailable ? 0.52 : 0.36)

                Text {
                    id: volReadout
                    anchors.centerIn: parent
                    text: !ShellCorona.audioAvailable
                        ? qsTranslate("FinnOS", "Unavailable")
                        : (ShellCorona.audioMuted
                            ? qsTranslate("FinnOS", "Muted")
                            : (root.volumePct + "%"))
                    color: "#FFFFFF"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                }
            }
        }

        // Exact 50px Bottom Bar at y=206 with rounded bottom corners matching panel
        FinnSquircle {
            x: 0
            y: 206
            width: 444
            height: 50
            topLeftRadius: 0
            topRightRadius: 0
            bottomLeftRadius: FinnTheme.radiusLg
            bottomRightRadius: FinnTheme.radiusLg
            borderWidth: 0
            specularRim: false
            color: FinnTheme.glassFooter

            // Live Battery / Plugged-in status pill
            Item {
                id: batteryPill
                readonly property int maxWidth: 280
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(maxWidth, batFooterIcon.width + batStatusRow.spacing + batStatusText.width + 16)
                height: 32
                activeFocusOnTab: root.shown

                Accessible.role: Accessible.Button
                Accessible.name: qsTranslate("FinnOS", "Power") + ", " + ShellCorona.batteryText
                Accessible.description: qsTranslate("FinnOS", "Open Power Settings")
                Accessible.onPressAction: ShellCorona.openSettings("power")

                Keys.onReturnPressed: function(event) { ShellCorona.openSettings("power"); event.accepted = true }
                Keys.onSpacePressed: function(event) { ShellCorona.openSettings("power"); event.accepted = true }
                Keys.onTabPressed: function(event) { root.moveFocus(batteryPill, 1); event.accepted = true }
                Keys.onBacktabPressed: function(event) { root.moveFocus(batteryPill, -1); event.accepted = true }
                Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }

                Rectangle {
                    anchors.fill: parent
                    radius: FinnTheme.radiusMd
                    color: batFooterMa.containsPress
                        ? FinnTheme.surfacePressed
                        : ((batFooterMa.containsMouse || batteryPill.activeFocus)
                            ? FinnTheme.surfaceHover
                            : root.hoverClear)

                    Behavior on color {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                }

                FinnFocusRing {
                    anchors.fill: parent
                    anchors.margins: 0
                    shown: batteryPill.activeFocus
                    radiusValue: FinnTheme.radiusMd
                }

                Row {
                    id: batStatusRow
                    anchors.left: parent.left
                    anchors.leftMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    FinnIcon {
                        id: batFooterIcon
                        name: ShellCorona.batteryIcon
                        size: 20
                        tint: (ShellCorona.batteryAvailable && !ShellCorona.batteryCharging && ShellCorona.batteryPercent <= 15)
                            ? FinnTheme.danger
                            : FinnTheme.ink
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        id: batStatusText
                        text: ShellCorona.batteryText
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.Medium
                        elide: Text.ElideRight
                        maximumLineCount: 1
                        width: Math.min(implicitWidth, Math.max(0, batteryPill.maxWidth - 16 - batFooterIcon.width - batStatusRow.spacing))
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                MouseArea {
                    id: batFooterMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: ShellCorona.openSettings("power")
                }
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 8

                FinnIconButton {
                    id: themeToggleBtn
                    iconName: FinnTheme.dark ? "sun-01" : "moon"
                    buttonSize: 32
                    iconSize: 19
                    active: FinnTheme.dark
                    tooltipText: FinnTheme.dark
                        ? qsTranslate("FinnOS", "Switch to Light appearance")
                        : qsTranslate("FinnOS", "Switch to Dark appearance")
                    Accessible.role: Accessible.CheckBox
                    Accessible.name: qsTranslate("FinnOS", "Dark mode")
                    Accessible.description: tooltipText
                    Accessible.checked: FinnTheme.dark
                    Accessible.onPressAction: FinnTheme.dark = !FinnTheme.dark
                    Keys.onTabPressed: function(event) { root.moveFocus(themeToggleBtn, 1); event.accepted = true }
                    Keys.onBacktabPressed: function(event) { root.moveFocus(themeToggleBtn, -1); event.accepted = true }
                    Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                    onClicked: FinnTheme.dark = !FinnTheme.dark
                }

                FinnIconButton {
                    id: appearanceBtn
                    iconName: "edit-01"
                    buttonSize: 32
                    iconSize: 19
                    tooltipText: qsTranslate("FinnOS", "Appearance")
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTranslate("FinnOS", "Appearance")
                    Accessible.description: qsTranslate("FinnOS", "Open Appearance Settings")
                    Accessible.onPressAction: ShellCorona.openSettings("appearance")
                    Keys.onTabPressed: function(event) { root.moveFocus(appearanceBtn, 1); event.accepted = true }
                    Keys.onBacktabPressed: function(event) { root.moveFocus(appearanceBtn, -1); event.accepted = true }
                    Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                    onClicked: ShellCorona.openSettings("appearance")
                }

                FinnIconButton {
                    id: settingsBtn
                    iconName: "settings-03"
                    buttonSize: 32
                    iconSize: 19
                    tooltipText: qsTranslate("FinnOS", "Settings")
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTranslate("FinnOS", "Settings")
                    Accessible.description: qsTranslate("FinnOS", "Open Settings")
                    Accessible.onPressAction: ShellCorona.openSettings()
                    Keys.onTabPressed: function(event) { root.moveFocus(settingsBtn, 1); event.accepted = true }
                    Keys.onBacktabPressed: function(event) { root.moveFocus(settingsBtn, -1); event.accepted = true }
                    Keys.onEscapePressed: function(event) { ShellCorona.closePanels(); event.accepted = true }
                    onClicked: ShellCorona.openSettings()
                }
            }
        }
    }
}
