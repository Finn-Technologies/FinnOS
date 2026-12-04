import QtQuick
import FinnUI 1.0

// Exact Figma Control Center (11:19 / 11:216: 444x300, r=12, C1/C2 fixed!):
// - Top-left: Wi-Fi (211x42) & Bluetooth (211x42) toggle tiles
// - Top-right: Media Control card (211x94, 82x82 art, progress bar, transport buttons)
// - Middle: Full-width Brightness (432x36) & Volume (432x36) pill sliders
// - Bottom: 50px frosted footer bar at y=250 with Dark/Light & Settings (settings-03)
Item {
    id: root
    property bool shown: false

    width: 444
    height: 256
    visible: openSpring.value > 0.01
    opacity: Math.max(0.0, Math.min(1.0, openSpring.value))
    transform: Translate { y: (1.0 - openSpring.value) * 8 }
    scale: 0.985 + 0.015 * openSpring.value

    FinnSpring {
        id: openSpring
        preset: "snappy"
    }
    Component.onCompleted: openSpring.snap(shown ? 1.0 : 0.0)
    onShownChanged: openSpring.target = shown ? 1.0 : 0.0

    FinnGlassPanel {
        anchors.fill: parent
        radius: FinnTheme.radiusLg
        shadow: false
        backdropBlur: !ShellCorona.waylandSession

        MouseArea { anchors.fill: parent }

        // Top Grid: Left column (Wi-Fi + Bluetooth) & Right column (Media Control)
        Item {
            x: 6
            y: 6
            width: 432
            height: 94

            // Network Card (Wi-Fi or Ethernet — expands cleanly if Bluetooth hardware is absent)
            FinnSquircle {
                x: 0
                y: 0
                width: 211
                height: ShellCorona.bluetoothAvailable ? 42 : 94
                radius: FinnTheme.radiusSm
                color: netCardMa.containsPress
                    ? FinnTheme.surfacePressed
                    : (netCardMa.containsMouse
                        ? FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.90 : 0.92)
                        : FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.72 : 0.72))
                borderWidth: 0
                specularRim: false

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: ShellCorona.bluetoothAvailable ? 6 : 14
                    anchors.rightMargin: 12
                    spacing: ShellCorona.bluetoothAvailable ? 10 : 12

                    Rectangle {
                        width: ShellCorona.bluetoothAvailable ? 32 : 42
                        height: ShellCorona.bluetoothAvailable ? 32 : 42
                        radius: width / 2
                        anchors.verticalCenter: parent.verticalCenter
                        color: ShellCorona.networkActive
                            ? FinnTheme.accent
                            : FinnTheme.mute

                        FinnIcon {
                            anchors.centerIn: parent
                            name: ShellCorona.networkIcon
                            size: ShellCorona.bluetoothAvailable ? 18 : 22
                            tint: "#FFFFFF"
                        }
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: ShellCorona.bluetoothAvailable ? 150 : 132
                        spacing: ShellCorona.bluetoothAvailable ? 1 : 3
                        Text {
                            text: ShellCorona.networkTitle
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: ShellCorona.bluetoothAvailable ? 13 : 14
                            font.weight: Font.Medium
                        }
                        Text {
                            text: ShellCorona.networkSubtitle
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: ShellCorona.bluetoothAvailable ? 11 : 12
                            elide: Text.ElideRight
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
                visible: ShellCorona.bluetoothAvailable
                x: 0
                y: 52
                width: 211
                height: 42
                radius: FinnTheme.radiusSm
                color: btCardMa.containsPress
                    ? FinnTheme.surfacePressed
                    : (btCardMa.containsMouse
                        ? FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.90 : 0.92)
                        : FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.72 : 0.72))
                borderWidth: 0
                specularRim: false

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 5
                    anchors.rightMargin: 8
                    spacing: 10

                    Rectangle {
                        width: 32
                        height: 32
                        radius: 16
                        anchors.verticalCenter: parent.verticalCenter
                        color: ShellCorona.bluetoothAvailable && ShellCorona.bluetoothEnabled
                            ? FinnTheme.accent
                            : FinnTheme.mute

                        FinnIcon {
                            anchors.centerIn: parent
                            name: ShellCorona.bluetoothEnabled ? "bluetooth" : "bluetooth-off"
                            size: 18
                            tint: "#FFFFFF"
                        }
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: 152
                        spacing: 1
                        Text {
                            text: qsTranslate("FinnOS", "Bluetooth")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                        Text {
                            text: ShellCorona.bluetoothSubtitle
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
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
                x: 221
                y: 0
                width: 211
                height: 94
                radius: FinnTheme.radiusSm
                color: FinnTheme.withAlpha(FinnTheme.tile, 0.72)
                borderWidth: 0
                specularRim: false

                // 82x82 Album Art Well (Figma 11:266)
                Rectangle {
                    x: 6
                    y: 6
                    width: 82
                    height: 82
                    radius: 4
                    color: FinnTheme.surfaceInput

                    FinnIcon {
                        anchors.centerIn: parent
                        name: "volume-02"
                        size: 26
                        tint: FinnTheme.mute
                    }
                }

                Column {
                    x: 96
                    y: 10
                    width: 108
                    spacing: 3

                    Text {
                        text: ShellCorona.mediaTitle
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        elide: Text.ElideRight
                        width: parent.width
                    }

                    Text {
                        text: ShellCorona.mediaArtist.length > 0 ? ShellCorona.mediaArtist : "Idle"
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        elide: Text.ElideRight
                        width: parent.width
                    }

                    // Progress track (Figma 11:275: 103x4)
                    Rectangle {
                        width: 103
                        height: 4
                        radius: 2
                        color: FinnTheme.withAlpha(FinnTheme.ink, 0.20)
                        Rectangle {
                            width: parent.width * ShellCorona.mediaProgress
                            height: parent.height
                            radius: 2
                            color: FinnTheme.ink
                        }
                    }

                    // Transport buttons (Figma 16:11, 16:2, 16:8)
                    Row {
                        spacing: 12
                        anchors.horizontalCenter: parent.horizontalCenter
                        opacity: ShellCorona.mediaAvailable ? 1.0 : 0.40

                        FinnIconButton {
                            iconName: "backward"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            onClicked: ShellCorona.mediaPrev()
                        }
                        FinnIconButton {
                            iconName: ShellCorona.mediaPlaying ? "pause" : "play"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            onClicked: ShellCorona.mediaPlayPause()
                        }
                        FinnIconButton {
                            iconName: "forward"
                            buttonSize: 22
                            iconSize: 16
                            enabled: ShellCorona.mediaAvailable
                            onClicked: ShellCorona.mediaNext()
                        }
                    }
                }
            }
        }

        // Brightness Pill Slider (x=6, y=110, 432x38)
        FinnSlider {
            x: 6
            y: 110
            width: 432
            height: 38
            mode: "pill"
            iconName: "sun-dim"
            enabled: ShellCorona.brightnessAvailable
            value: ShellCorona.brightnessAvailable ? ShellCorona.brightnessLevel : 0.0
            onMoved: (v) => ShellCorona.setBrightness(v)
        }

        // Volume Pill Slider (x=6, y=158, 432x38) with live mute/level icon
        Item {
            x: 6
            y: 158
            width: 432
            height: 38

            FinnSlider {
                anchors.fill: parent
                mode: "pill"
                iconName: ShellCorona.volumeIcon
                enabled: ShellCorona.audioAvailable
                value: (ShellCorona.audioAvailable && !ShellCorona.audioMuted) ? ShellCorona.volumeLevel : 0.0
                onMoved: (v) => ShellCorona.setVolume(v)
            }

            // Clicking the speaker icon on the left edge toggles PipeWire mute
            MouseArea {
                x: 0
                y: 0
                width: 38
                height: 38
                enabled: ShellCorona.audioAvailable
                cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                onClicked: ShellCorona.toggleMute()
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
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                width: batStatusRow.implicitWidth + 16
                height: 32

                Rectangle {
                    anchors.fill: parent
                    radius: 8
                    color: batFooterMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                }

                Row {
                    id: batStatusRow
                    anchors.centerIn: parent
                    spacing: 8

                    FinnIcon {
                        name: ShellCorona.batteryIcon
                        size: 20
                        tint: (ShellCorona.batteryAvailable && !ShellCorona.batteryCharging && ShellCorona.batteryPercent <= 15)
                            ? FinnTheme.danger
                            : FinnTheme.ink
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: ShellCorona.batteryText
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.Medium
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
                anchors.rightMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10

                FinnIconButton {
                    iconName: "edit-01"
                    buttonSize: 32
                    iconSize: 20
                    onClicked: ShellCorona.openSettings("appearance")
                }

                FinnIconButton {
                    iconName: "settings-03"
                    buttonSize: 32
                    iconSize: 20
                    onClicked: ShellCorona.openSettings()
                }
            }
        }
    }
}
