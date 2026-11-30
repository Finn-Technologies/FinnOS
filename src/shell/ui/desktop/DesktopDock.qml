import QtQuick
import FinnUI 1.0

// Exact Figma Desktop Taskbar (4:58):
// Four frosted-glass pills separated by 15px gaps, height 44px, radius 12px, cornerSmoothing 0.6:
//   [Apps 254x44]  [Home Buttons 130x44]  [Hardware Options 130x44]  [Time 154x44]
Row {
    id: root
    spacing: 15
    height: 44

    readonly property var dockList: ShellCorona.dockItems
    property var hoveredTile: null

    // When a window reaches the taskbar, the dock slides down to the display
    // edge and its four frosted pills give up their own backgrounds so the
    // single full-width taskbar surface in DesktopShell can carry them.
    readonly property bool unified: ShellCorona.dockDocked
    // Space the unified bar keeps above and below the pill row.
    readonly property int dockInset: 4
    // 0 = four separate pills, 1 = one unified bar. Animated so the pill
    // backgrounds cross-fade into the bar instead of blinking out.
    property real unifyProgress: unified ? 1.0 : 0.0

    Behavior on unifyProgress {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
    }

    readonly property color pillBase: FinnTheme.dark ? "#78101520" : "#78FFFFFF"
    readonly property color pillBorderBase: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.14) : "#18000000"
    readonly property color pillFill: Qt.rgba(pillBase.r, pillBase.g, pillBase.b,
                                              pillBase.a * (1.0 - unifyProgress))
    readonly property color pillBorder: Qt.rgba(pillBorderBase.r, pillBorderBase.g,
                                                pillBorderBase.b,
                                                pillBorderBase.a * (1.0 - unifyProgress))
    readonly property real pillBorderWidth: 0.75 * (1.0 - unifyProgress)
    readonly property bool pillBackdropBlur: !ShellCorona.waylandSession && !unified

    // 1. Pinned & Live Open/Minimized Apps Taskbar Pill (Figma 11:46: 254x44 base, expands smoothly for unpinned open apps)
    FinnGlassPanel {
        id: appsPill
        width: Math.max(60, appsRow.implicitWidth + 12)
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        radius: FinnTheme.radiusLg
        shadow: false
        fillColor: root.pillFill
        borderColor: root.pillBorder
        borderWidth: root.pillBorderWidth
        backdropBlur: root.pillBackdropBlur

        Behavior on width {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }

        Row {
            id: appsRow
            anchors.centerIn: parent
            spacing: 10

            Repeater {
                model: root.dockList
                delegate: Row {
                    spacing: 10
                    anchors.verticalCenter: parent.verticalCenter

                    // Subtle vertical hairline divider separating pinned apps from dynamically-opened unpinned apps
                    Rectangle {
                        visible: modelData.separatorBefore === true
                        width: 1
                        height: 22
                        radius: 0.5
                        anchors.verticalCenter: parent.verticalCenter
                        color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.22) : FinnTheme.withAlpha("#000000", 0.16)
                    }

                    Item {
                        id: tileWrap
                        width: 32
                        height: 36
                        anchors.verticalCenter: parent.verticalCenter

                        readonly property bool showTooltip: iconMa.containsMouse && ShellCorona.activePanel.length === 0 && (modelData.name || "").length > 0

                        onShowTooltipChanged: {
                            if (showTooltip) {
                                root.hoveredTile = tileWrap
                                const pt = tooltipBubble.mapToItem(null, 0, 0)
                                ShellCorona.setHoverBlurRect(pt.x, pt.y, tooltipBubble.width, tooltipBubble.height, tooltipBubble.radius)
                            } else if (root.hoveredTile === tileWrap) {
                                root.hoveredTile = null
                                ShellCorona.clearHoverBlurRect()
                            }
                        }

                        Component.onDestruction: {
                            if (root.hoveredTile === tileWrap) {
                                root.hoveredTile = null
                                ShellCorona.clearHoverBlurRect()
                            }
                        }

                        // Floating app-name bubble above the hovered dock icon
                        FinnGlassPanel {
                            id: tooltipBubble
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.top
                            anchors.bottomMargin: 12
                            width: tooltipText.implicitWidth + 20
                            height: 28
                            radius: FinnTheme.radiusMd
                            fillColor: FinnTheme.dark ? "#D6161922" : "#E6F8FAFC"
                            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1A000000"
                            borderWidth: 0.6
                            shadow: false
                            backdropBlur: !ShellCorona.waylandSession
                            z: 50
                            visible: opacity > 0.01
                            opacity: tileWrap.showTooltip ? 1.0 : 0.0

                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                            }

                            Text {
                                id: tooltipText
                                anchors.centerIn: parent
                                text: modelData.name || ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }
                        }

                        // Subtle hover highlight when not active (no icon morphing on hover)
                        Rectangle {
                            x: -3
                            y: 0
                            width: 38
                            height: 36
                            radius: 9
                            color: iconMa.containsPress ? FinnTheme.surfacePressed : FinnTheme.surfaceHover
                            opacity: (iconMa.containsMouse && modelData.active !== true) ? 1.0 : 0.0

                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 90; easing.type: Easing.OutCubic }
                            }
                        }

                        // Active focused window luminous pill highlight behind icon
                        Rectangle {
                            visible: modelData.active === true
                            x: -3
                            y: 0
                            width: 38
                            height: 36
                            radius: 9
                            color: FinnTheme.dark
                                ? FinnTheme.withAlpha("#FFFFFF", 0.20)
                                : FinnTheme.withAlpha("#FFFFFF", 0.78)
                            border.color: FinnTheme.dark
                                ? FinnTheme.withAlpha("#FFFFFF", 0.12)
                                : FinnTheme.withAlpha("#000000", 0.08)
                            border.width: 0.5
                        }

                        Item {
                            width: 32
                            height: 32
                            anchors.horizontalCenter: parent.horizontalCenter
                            y: 1
                            opacity: modelData.minimized === true ? 0.52 : 1.0

                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                            }

                            FinnIcon {
                                anchors.centerIn: parent
                                name: modelData.icon
                                size: 32
                                monochrome: false
                            }
                        }

                        // Running state indicator:
                        // - Active open app:   14x3px vibrant #007BFF accent pill
                        // - Inactive open app: 5x3px crisp ink pill
                        // - Minimized app:     4x4px muted hollow/soft dot
                        Rectangle {
                            visible: modelData.running === true
                            width: modelData.active === true ? 14 : (modelData.minimized === true ? 4 : 6)
                            height: 3
                            radius: 1.5
                            color: modelData.active === true
                                ? FinnTheme.accent
                                : (modelData.minimized === true
                                    ? FinnTheme.withAlpha(FinnTheme.ink, 0.30)
                                    : FinnTheme.withAlpha(FinnTheme.ink, 0.65))
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: -1

                            Behavior on width {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
                            }
                        }

                        MouseArea {
                            id: iconMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                ShellCorona.handleDockAppClick(modelData.appId, modelData.windowId || "")
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Navigation / Home Buttons Pill (Figma 11:34: 130x44: Search, Home, Open Windows)
    FinnGlassPanel {
        id: navPill
        width: 130
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        radius: FinnTheme.radiusLg
        shadow: false
        fillColor: root.pillFill
        borderColor: root.pillBorder
        borderWidth: root.pillBorderWidth
        backdropBlur: root.pillBackdropBlur

        readonly property int activeNavIdx: {
            if (ShellCorona.activePanel === "search") return 0
            if (ShellCorona.activePanel === "home") return 1
            if (ShellCorona.activePanel === "windows") return 2
            return -1
        }

        FinnSpring { id: highlightX; preset: "snappy" }
        Component.onCompleted: highlightX.snap(activeNavIdx >= 0 ? activeNavIdx * 43 : 0)
        onActiveNavIdxChanged: {
            if (activeNavIdx >= 0) highlightX.target = activeNavIdx * 43
        }

        // Sliding active button highlight (Figma 4:57: 44x44 at x=43, y=0; Figma 4:245: 44x44 at x=0, y=0)
        FinnSquircle {
            visible: navPill.activeNavIdx >= 0
            x: highlightX.value
            y: 0
            width: 44
            height: 44
            radius: 10
            color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.25) : "#FFFFFF"
            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : "#0D000000"
            borderWidth: 0.5
            specularRim: false
        }

        Row {
            anchors.centerIn: parent
            spacing: 15

            FinnIconButton {
                iconName: "search-01"
                buttonSize: 28
                iconSize: 24
                radius: 8
                iconColor: FinnTheme.ink
                onClicked: ShellCorona.togglePanel("search")
            }

            FinnIconButton {
                iconName: "home-filled"
                buttonSize: 28
                iconSize: 24
                radius: 8
                iconColor: FinnTheme.ink
                onClicked: ShellCorona.togglePanel("home")
            }

            FinnIconButton {
                iconName: "view-open-windows"
                buttonSize: 28
                iconSize: 24
                radius: 8
                iconColor: FinnTheme.ink
                onClicked: ShellCorona.togglePanel("windows")
            }
        }
    }

    // 3. Hardware Options Pill (Figma 11:23: Live Volume, Network/Ethernet/Wi-Fi, Battery/AC -> Control Center)
    FinnGlassPanel {
        id: hwPill
        width: ShellCorona.batteryAvailable ? 164 : 130
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        radius: FinnTheme.radiusLg
        shadow: false
        fillColor: root.pillFill
        borderColor: root.pillBorder
        borderWidth: root.pillBorderWidth
        backdropBlur: root.pillBackdropBlur

        // Selected highlight inset (Figma 11:204)
        FinnSquircle {
            visible: ShellCorona.activePanel === "control"
            anchors.fill: parent
            anchors.margins: 3
            radius: 9
            color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.25) : "#FFFFFF"
            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : "#0D000000"
            borderWidth: 0.5
            specularRim: false
        }

        Row {
            anchors.centerIn: parent
            spacing: ShellCorona.batteryAvailable ? 13 : 15

            FinnIcon {
                name: ShellCorona.volumeIcon
                size: 24
                tint: FinnTheme.ink
                opacity: (!ShellCorona.audioAvailable || ShellCorona.audioMuted) ? 0.50 : 1.0
                anchors.verticalCenter: parent.verticalCenter
            }

            FinnIcon {
                name: ShellCorona.networkIcon
                size: 24
                tint: FinnTheme.ink
                opacity: ShellCorona.networkActive ? 1.0 : 0.50
                anchors.verticalCenter: parent.verticalCenter
            }

            Row {
                spacing: 4
                anchors.verticalCenter: parent.verticalCenter

                FinnIcon {
                    name: ShellCorona.batteryIcon
                    size: 24
                    tint: (ShellCorona.batteryAvailable && !ShellCorona.batteryCharging && ShellCorona.batteryPercent <= 15)
                        ? FinnTheme.danger
                        : FinnTheme.ink
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    visible: ShellCorona.batteryAvailable
                    text: ShellCorona.batteryPercent + "%"
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: ShellCorona.togglePanel("control")
        }
    }

    // 4. Date & Time Pill (Figma 11:21: 154x44 -> Notification Center)
    FinnGlassPanel {
        id: timePill
        width: 154
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        radius: FinnTheme.radiusLg
        shadow: false
        fillColor: root.pillFill
        borderColor: root.pillBorder
        borderWidth: root.pillBorderWidth
        backdropBlur: root.pillBackdropBlur

        // Selected highlight inset when Notification Center is open
        FinnSquircle {
            visible: ShellCorona.activePanel === "notifications"
            anchors.fill: parent
            anchors.margins: 3
            radius: 9
            color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.25) : "#FFFFFF"
            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : "#0D000000"
            borderWidth: 0.5
            specularRim: false
        }

        Row {
            anchors.centerIn: parent
            spacing: 8

            Text {
                text: ShellCorona.dockDateText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }

            Text {
                text: ShellCorona.dockTimeText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: ShellCorona.togglePanel("notifications")
        }
    }
}
